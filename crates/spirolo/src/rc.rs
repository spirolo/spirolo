//! Reading `.spirolorc.jsonc`: the project-local config the binary honours.
//!
//! The file is optional. Absent, the model builds with its defaults and every rule runs on
//! its built-ins; present, its `handlers` globs replace the recogniser's built-in
//! handler-file set, its `inputs.mutation` globs name the mutation reports the binary reads,
//! its `inputs.churn` names the `git log --numstat` file it reads, and the rest of its keys
//! feed the rules. Every key `spirolo init` writes — `handlers`, `inputs`, `dataLayer`,
//! `dataLayerScope`, `urlSources`, `claims`, `env`, `rules` — is read here, so the config is
//! not partly decorative. A file that does not parse never aborts the run: it becomes one
//! diagnostic carrying the parser's line and column, and the run falls back to defaults. An
//! entry the reader does not take (an unknown key or rule name, a value of the wrong type or
//! spelling) is one `spirolorc_ignored` warning naming its key path, and the run goes on with
//! the rest.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use jsonc_parser::errors::ParseError;
use jsonc_parser::{parse_to_value, JsonObject, JsonValue, ParseOptions};
use spirolo_model::{Diagnostic, Severity, Span};
use spirolo_rules::{ClaimDocument, Config, RuleConfig, Severity as RuleSeverity};

/// The name `spirolo` looks for in a project root.
pub(crate) const FILE_NAME: &str = ".spirolorc.jsonc";

/// What `.spirolorc.jsonc` asked for: the handler globs the model reads and the [`Config`]
/// every rule reads.
#[derive(Debug, Default)]
pub(crate) struct Rc {
    /// The `handlers` globs, naming the files handlers are read from.
    pub handler_globs: Vec<String>,
    /// The `inputs.mutation` globs, naming the mutation reports the binary reads and hands
    /// to `spirolo-inputs`. Empty when the key is absent, so the caller falls back to the
    /// default report path.
    pub mutation_globs: Vec<String>,
    /// The `inputs.churn` file, relative to the project root: `git log --numstat` output the
    /// binary reads into the model's churn table. `None` when the key is absent; `--churn`
    /// overrides it.
    pub churn_file: Option<String>,
    /// The keys the rules read: data layer, url sources, claims, env, per-rule overrides.
    pub config: Config,
}

/// The default `inputs.mutation` glob: Stryker's own report path under any package, so a
/// first run reads a committed report with no configuration.
pub(crate) const DEFAULT_MUTATION_GLOB: &str = "**/reports/mutation/mutation.json";

/// Load the rc from a project root: reads `root/.spirolorc.jsonc`.
///
/// A missing (or unreadable) file is the empty config and no diagnostic; a malformed file
/// is the empty config plus one `spirolorc_parse_failed` diagnostic located at the parse
/// error, so the run continues on defaults rather than aborting.
pub(crate) fn load(root: &Path) -> (Rc, Vec<Diagnostic>) {
    load_path(&root.join(FILE_NAME))
}

/// Load the rc from an explicit path, as `--config <path>` supplies.
///
/// The diagnostics name the given path rather than the default file name, so a malformed
/// external config points at the file the user pointed the flag at. A path that does not
/// exist is treated as no config (empty, no diagnostic): the caller has already checked
/// the path when the flag was given, so a missing default beside a repo is not an error.
pub(crate) fn load_path(path: &Path) -> (Rc, Vec<Diagnostic>) {
    let name = display_name(path);
    let Ok(source) = std::fs::read_to_string(path) else {
        return (Rc::default(), Vec::new());
    };
    match parse_to_value(&source, &ParseOptions::default()) {
        // A `handlers` glob that does not compile is the model's to report: it emits one
        // `glob_invalid` diagnostic per such glob, naming this file, while building its
        // matcher (see `BuildOptions::handler_globs_source`).
        Ok(value) => {
            let (mut rc, mut diagnostics) = from_value(value, &name);
            diagnostics.extend(reject_hygiene_error(&mut rc.config, &name));
            (rc, diagnostics)
        }
        Err(error) => (
            Rc::default(),
            vec![parse_diagnostic(&source, &error, &name)],
        ),
    }
}

/// The name a diagnostic about a config file carries: its file name, or the default
/// name when the path has none the model can spell.
pub(crate) fn display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(FILE_NAME)
        .to_owned()
}

/// Resolve the config path a run should read: the `--config` value when given, else the
/// default file in `root`. Returns an error only when an explicit `--config` path does not
/// exist, so a mistyped flag is a diagnostic-worthy failure rather than a silent fallback.
pub(crate) fn resolve_config_path(root: &Path, config: Option<&Path>) -> Result<PathBuf, String> {
    let Some(path) = config else {
        return Ok(root.join(FILE_NAME));
    };
    if path.is_file() {
        Ok(path.to_path_buf())
    } else {
        Err(format!("config file {} does not exist", path.display()))
    }
}

/// Read the claims documents the config names, so `gate-truth`'s claims half can diff them.
///
/// Each `claims` entry is a repo-relative path under `root`; this reads the file's lines into a
/// [`ClaimDocument`] the rules crate reads (the crate itself never touches a file). A path that
/// does not exist or cannot be read is skipped silently — the rule then reports no disagreement
/// in a document it could not open, which is the honest, conservative default. Paths are
/// normalised to slash-separated form so a finding names the same path on every platform, and
/// the result is sorted by path so two runs produce byte-identical findings.
pub(crate) fn read_claim_documents(root: &Path, claims: &[String]) -> Vec<ClaimDocument> {
    let mut documents: Vec<ClaimDocument> = claims
        .iter()
        .filter_map(|claim| {
            let path = root.join(claim);
            let source = std::fs::read_to_string(&path).ok()?;
            Some(ClaimDocument {
                path: claim.replace('\\', "/"),
                lines: source.lines().map(str::to_owned).collect(),
            })
        })
        .collect();
    documents.sort_by(|a, b| a.path.cmp(&b.path));
    documents
}

/// Read the config out of a parsed value: `handlers` feeds the model, the rest feeds the
/// rules. Every entry the reader does not take, a key it does not know or a value of the
/// wrong type or spelling, is one `spirolorc_ignored` warning rather than a guess. Takes the
/// value by value so nested objects (`env`, `rules`) can be moved out and iterated.
fn from_value(value: Option<JsonValue<'_>>, file: &str) -> (Rc, Vec<Diagnostic>) {
    let mut rc = Rc::default();
    let mut ignored = Ignored::new(file);
    let mut object = match value {
        None => return (rc, ignored.diagnostics),
        Some(JsonValue::Object(object)) => object,
        Some(other) => {
            ignored.push(
                "the config",
                &format!("is {}, not an object; it was ignored", kind(&other)),
            );
            return (rc, ignored.diagnostics);
        }
    };
    rc.handler_globs = ignored.string_list(&mut object, "", "handlers");
    if let Some(mut inputs) = ignored.object(&mut object, "inputs") {
        rc.mutation_globs = ignored.string_list(&mut inputs, "inputs", "mutation");
        rc.churn_file = ignored
            .string(&mut inputs, "inputs", "churn", "it was ignored")
            .map(Cow::into_owned);
        ignored.unknown_keys("inputs", inputs);
    }
    rc.config.data_layer = ignored.string_list(&mut object, "", "dataLayer");
    rc.config.data_layer_scope = ignored.string_list(&mut object, "", "dataLayerScope");
    rc.config.url_sources = ignored.string_list(&mut object, "", "urlSources");
    rc.config.claims = ignored.string_list(&mut object, "", "claims");
    rc.config.env = string_map(ignored.object(&mut object, "env"), &mut ignored);
    rc.config.rules = rules_map(ignored.object(&mut object, "rules"), &mut ignored);
    ignored.unknown_keys("", object);
    (rc, ignored.diagnostics)
}

/// The key path of `name` inside the object at `parent` (`""` for the top level), as a
/// warning names it: `inputs.churn`, `rules."dead-skip"`. A key that is not a plain word is
/// quoted, so a rule name reads as the string the config spells.
fn key_path(parent: &str, name: &str) -> String {
    let plain = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let key = if plain {
        name.to_owned()
    } else {
        format!("{name:?}")
    };
    if parent.is_empty() {
        key
    } else {
        format!("{parent}.{key}")
    }
}

/// What a JSON value is, as a warning names it: `a string`, `null`.
const fn kind(value: &JsonValue<'_>) -> &'static str {
    match value {
        JsonValue::String(_) => "a string",
        JsonValue::Number(_) => "a number",
        JsonValue::Boolean(_) => "a boolean",
        JsonValue::Object(_) => "an object",
        JsonValue::Array(_) => "a list",
        JsonValue::Null => "null",
    }
}

/// The entries of an object in key order, so two runs warn about them in the same order.
fn sorted(object: JsonObject<'_>) -> Vec<(Cow<'_, str>, JsonValue<'_>)> {
    let mut entries: Vec<_> = object.into_iter().collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

/// One `spirolorc_ignored` warning per entry of the config Spirolo does not read, naming the
/// entry's key path and what was wrong with it. A warning, not an error: the run goes on with
/// what could be read, and `check` exits as it would without the entry.
struct Ignored<'f> {
    file: &'f str,
    diagnostics: Vec<Diagnostic>,
}

impl<'f> Ignored<'f> {
    const fn new(file: &'f str) -> Self {
        Self {
            file,
            diagnostics: Vec::new(),
        }
    }

    /// Say that the entry at `path` was not read, and why.
    fn push(&mut self, path: &str, why: &str) {
        self.diagnostics.push(Diagnostic {
            code: "spirolorc_ignored".to_owned(),
            severity: Severity::Warning,
            file: Some(self.file.to_owned()),
            span: None,
            message: format!("{}: {path} {why}", self.file),
        });
    }

    /// The object at `name`, taken out of the top level. A value there that is not an
    /// object is named and ignored.
    fn object<'a>(&mut self, object: &mut JsonObject<'a>, name: &str) -> Option<JsonObject<'a>> {
        match object.take(name)? {
            JsonValue::Object(found) => Some(found),
            other => {
                self.push(
                    &key_path("", name),
                    &format!("is {}, not an object; it was ignored", kind(&other)),
                );
                None
            }
        }
    }

    /// The strings of the list at `name`, taken out of the object at `parent`. A value there
    /// that is not a list, or an element that is not a string, is named and ignored.
    fn string_list(
        &mut self,
        object: &mut JsonObject<'_>,
        parent: &str,
        name: &str,
    ) -> Vec<String> {
        let path = key_path(parent, name);
        match object.take(name) {
            None => Vec::new(),
            Some(JsonValue::Array(array)) => array
                .into_iter()
                .enumerate()
                .filter_map(|(index, element)| match element {
                    JsonValue::String(text) => Some(text.into_owned()),
                    other => {
                        self.push(
                            &format!("{path}[{index}]"),
                            &format!("is {}, not a string; it was ignored", kind(&other)),
                        );
                        None
                    }
                })
                .collect(),
            Some(other) => {
                self.push(
                    &path,
                    &format!("is {}, not a list; it was ignored", kind(&other)),
                );
                Vec::new()
            }
        }
    }

    /// The string at `name`, taken out of the object at `parent`. A value there that is not
    /// a string is named, with the `consequence` of ignoring it.
    fn string<'a>(
        &mut self,
        object: &mut JsonObject<'a>,
        parent: &str,
        name: &str,
        consequence: &str,
    ) -> Option<Cow<'a, str>> {
        match object.take(name)? {
            JsonValue::String(text) => Some(text),
            other => {
                self.push(
                    &key_path(parent, name),
                    &format!("is {}, not a string; {consequence}", kind(&other)),
                );
                None
            }
        }
    }

    /// The severity `text` spells, or `None` and a warning that the rule whose severity is
    /// at `path` keeps its default.
    fn severity(&mut self, path: &str, text: &str) -> Option<RuleSeverity> {
        let severity = RuleSeverity::parse(text);
        if severity.is_none() {
            self.push(
                path,
                &format!("is {text:?}, not error, warn or info; the rule keeps its default"),
            );
        }
        severity
    }

    /// The `maxRatio` of the rule entry at `parent`, taken out of it. A value that is not a
    /// number, or a number Rust does not read as one (`0x1`, which JSONC allows), is named
    /// and the rule keeps its default.
    fn max_ratio(&mut self, entry: &mut JsonObject<'_>, parent: &str) -> Option<f64> {
        let path = key_path(parent, "maxRatio");
        match entry.take("maxRatio")? {
            JsonValue::Number(number) => {
                let ratio = number.parse().ok();
                if ratio.is_none() {
                    self.push(
                        &path,
                        &format!("is {number}, not a decimal number; the rule keeps its default"),
                    );
                }
                ratio
            }
            other => {
                self.push(
                    &path,
                    &format!(
                        "is {}, not a number; the rule keeps its default",
                        kind(&other)
                    ),
                );
                None
            }
        }
    }

    /// One warning per key still in the object at `parent` once the keys Spirolo reads are
    /// taken out of it.
    fn unknown_keys(&mut self, parent: &str, object: JsonObject<'_>) {
        for (name, _) in sorted(object) {
            self.push(
                &key_path(parent, &name),
                "is not a key Spirolo reads; it was ignored",
            );
        }
    }
}

/// The `env` block as a sorted map of variable to assumed value. A value that is not a
/// string is named and ignored.
fn string_map(object: Option<JsonObject<'_>>, ignored: &mut Ignored) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for (name, value) in object.map_or_default(sorted) {
        if let JsonValue::String(value) = value {
            map.insert(name.into_owned(), value.into_owned());
        } else {
            ignored.push(
                &key_path("env", &name),
                &format!("is {}, not a string; it was ignored", kind(&value)),
            );
        }
    }
    map
}

/// The `rules` block: each entry a bare severity string or an object with `severity` and
/// options (`maxRatio`). A name no rule has, a severity other than `error`, `warn` or `info`,
/// an unknown option, or an entry that is neither a string nor an object is named and left
/// out, so the rule keeps its default.
fn rules_map(
    object: Option<JsonObject<'_>>,
    ignored: &mut Ignored,
) -> BTreeMap<String, RuleConfig> {
    let mut map = BTreeMap::new();
    for (name, value) in object.map_or_default(sorted) {
        let path = key_path("rules", &name);
        if spirolo_rules::rule_named(&name).is_none() {
            ignored.push(&path, "names no rule; it was ignored");
            continue;
        }
        match value {
            JsonValue::String(text) => {
                if let Some(severity) = ignored.severity(&path, &text) {
                    map.insert(
                        name.into_owned(),
                        RuleConfig {
                            severity: Some(severity),
                            max_ratio: None,
                        },
                    );
                }
            }
            JsonValue::Object(mut entry) => {
                let severity = ignored
                    .string(&mut entry, &path, "severity", "the rule keeps its default")
                    .and_then(|text| ignored.severity(&key_path(&path, "severity"), &text));
                let max_ratio = ignored.max_ratio(&mut entry, &path);
                ignored.unknown_keys(&path, entry);
                map.insert(
                    name.into_owned(),
                    RuleConfig {
                        severity,
                        max_ratio,
                    },
                );
            }
            other => ignored.push(
                &path,
                &format!(
                    "is {}, not a severity or an object; it was ignored",
                    kind(&other)
                ),
            ),
        }
    }
    map
}

/// Reject any hygiene rule raised to `error`, dropping the override and returning one
/// diagnostic per refused rule.
///
/// Hygiene findings are `warn` or `info` and never fail the build (PRD 0003, story 15): a
/// config that tries to raise one to `error` is a mistake the tool refuses rather than
/// silently honours or silently ignores. The override is dropped so the rule keeps its
/// default severity, and the diagnostic — `error`-level, so `check` treats it as a config
/// failure and exits 2 — names the rule so the fix is obvious. A rule in any other family is
/// left untouched: only hygiene is forbidden `error`.
fn reject_hygiene_error(config: &mut Config, file: &str) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for (name, entry) in &mut config.rules {
        if entry.severity == Some(RuleSeverity::Error) && is_hygiene_rule(name) {
            entry.severity = None;
            diagnostics.push(Diagnostic {
                code: "hygiene_severity_rejected".to_owned(),
                severity: Severity::Error,
                file: Some(file.to_owned()),
                span: None,
                message: format!(
                    "rule {name:?} is a hygiene rule and cannot be set to error; hygiene \
                     findings are warn or info and never fail the build"
                ),
            });
        }
    }
    diagnostics
}

/// Whether `name` is a rule in the `hygiene` family, so its `error` override is refused. A
/// name no rule has never reaches here: `rules_map` has already left it out with a
/// `spirolorc_ignored` warning.
fn is_hygiene_rule(name: &str) -> bool {
    spirolo_rules::rule_named(name)
        .is_some_and(|rule| rule.family() == spirolo_rules::Family::Hygiene)
}

/// One diagnostic for a `.spirolorc.jsonc` that did not parse, located at the parse error.
fn parse_diagnostic(source: &str, error: &ParseError, file: &str) -> Diagnostic {
    let start = u32::try_from(error.range().start).unwrap_or(u32::MAX);
    Diagnostic {
        code: "spirolorc_parse_failed".to_owned(),
        severity: Severity::Error,
        file: Some(file.to_owned()),
        span: Some(Span::locate(source, start, start)),
        message: format!("{file} is not valid JSONC: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{from_value, Rc};
    use jsonc_parser::{parse_to_value, ParseOptions};
    use spirolo_model::{Diagnostic, Severity};
    use spirolo_rules::Severity as RuleSeverity;

    fn read(source: &str) -> (Rc, Vec<Diagnostic>) {
        let value = parse_to_value(source, &ParseOptions::default()).unwrap();
        from_value(value, ".spirolorc.jsonc")
    }

    fn rc(source: &str) -> Rc {
        read(source).0
    }

    fn globs(source: &str) -> Vec<String> {
        rc(source).handler_globs
    }

    #[test]
    fn handlers_is_read_as_a_list_of_globs() {
        assert_eq!(
            globs("{ \"handlers\": [\"src/mocks/**\", \"test/msw/**\"] }"),
            ["src/mocks/**", "test/msw/**"]
        );
    }

    #[test]
    fn a_missing_handlers_key_is_no_globs() {
        assert!(globs("{ \"dataLayer\": [] }").is_empty());
    }

    #[test]
    fn a_non_string_glob_is_skipped_not_a_guess() {
        assert_eq!(globs("{ \"handlers\": [\"ok/**\", 7, true] }"), ["ok/**"]);
    }

    #[test]
    fn comments_and_trailing_commas_are_accepted() {
        assert_eq!(
            globs("{\n  // where handlers live\n  \"handlers\": [\"a/**\",],\n}"),
            ["a/**"]
        );
    }

    #[test]
    fn an_empty_document_is_the_empty_config() {
        assert!(Rc::default().handler_globs.is_empty());
        assert!(globs("").is_empty());
    }

    #[test]
    fn inputs_mutation_is_read_as_a_list_of_globs() {
        let mutation =
            rc(r#"{ "inputs": { "mutation": ["a/**/mutation.json", "b.json"] } }"#).mutation_globs;
        assert_eq!(mutation, ["a/**/mutation.json", "b.json"]);
    }

    #[test]
    fn inputs_churn_is_read_as_one_file() {
        let churn = rc(r#"{ "inputs": { "churn": "churn.numstat" } }"#).churn_file;
        assert_eq!(churn.as_deref(), Some("churn.numstat"));
    }

    #[test]
    fn a_missing_inputs_key_is_no_mutation_globs() {
        assert!(rc("{ \"handlers\": [] }").mutation_globs.is_empty());
    }

    #[test]
    fn every_reserved_key_is_read_into_the_config() {
        let config = rc(r#"{
                "handlers": ["src/mocks/**"],
                "dataLayer": ["@/supabaseClient"],
                "dataLayerScope": ["**/*.integration.*"],
                "urlSources": ["src/config/api.ts"],
                "claims": ["docs/PLAYBOOK.md"],
                "env": { "API_VERSION": "v1" }
            }"#)
        .config;
        assert_eq!(config.data_layer, ["@/supabaseClient"]);
        assert_eq!(config.data_layer_scope, ["**/*.integration.*"]);
        assert_eq!(config.url_sources, ["src/config/api.ts"]);
        assert_eq!(config.claims, ["docs/PLAYBOOK.md"]);
        assert_eq!(
            config.env.get("API_VERSION").map(String::as_str),
            Some("v1")
        );
    }

    /// A fresh empty directory under the OS temp dir, unique to `name`, for a file-reading test.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("spirolo-rc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn claims_documents_are_read_from_the_project_root() {
        let root = scratch("read");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(
            root.join("docs/PLAYBOOK.md"),
            "# Testing\ncoverage thresholds are enforced\n",
        )
        .unwrap();
        let documents = super::read_claim_documents(&root, &["docs/PLAYBOOK.md".to_owned()]);
        assert_eq!(documents.len(), 1);
        assert_eq!(documents[0].path, "docs/PLAYBOOK.md");
        assert_eq!(
            documents[0].lines,
            vec![
                "# Testing".to_owned(),
                "coverage thresholds are enforced".to_owned()
            ]
        );
    }

    #[test]
    fn a_missing_claims_document_is_skipped_not_an_error() {
        let root = scratch("missing");
        let documents = super::read_claim_documents(&root, &["docs/GONE.md".to_owned()]);
        assert!(
            documents.is_empty(),
            "a path that does not exist yields no document"
        );
    }

    #[test]
    fn a_hygiene_rule_set_to_error_is_rejected_with_a_diagnostic_naming_it() {
        let mut rc = rc(r#"{ "rules": {
                "duplicate-test": "error",
                "weak-assertion": "error"
            } }"#);
        let diagnostics = super::reject_hygiene_error(&mut rc.config, ".spirolorc.jsonc");

        // The hygiene rule's error override is dropped, leaving it on its default severity.
        assert_eq!(
            rc.config.rules.get("duplicate-test").unwrap().severity,
            None
        );
        // An audit rule can still be raised to error: only hygiene is refused.
        assert_eq!(
            rc.config.rules.get("weak-assertion").unwrap().severity,
            Some(RuleSeverity::Error)
        );

        assert_eq!(diagnostics.len(), 1, "one diagnostic, for the hygiene rule");
        assert_eq!(diagnostics[0].code, "hygiene_severity_rejected");
        assert_eq!(diagnostics[0].severity, spirolo_model::Severity::Error);
        assert!(
            diagnostics[0].message.contains("duplicate-test"),
            "the diagnostic names the rule: {}",
            diagnostics[0].message
        );
    }

    #[test]
    fn a_rule_entry_is_a_bare_severity_or_an_object_with_options() {
        let config = rc(r#"{ "rules": {
                "weak-assertion": { "severity": "error", "maxRatio": 0.08 },
                "dead-skip": "info"
            } }"#)
        .config;
        let weak = config.rules.get("weak-assertion").unwrap();
        assert_eq!(weak.severity, Some(RuleSeverity::Error));
        assert_eq!(weak.max_ratio, Some(0.08));
        let skip = config.rules.get("dead-skip").unwrap();
        assert_eq!(skip.severity, Some(RuleSeverity::Info));
    }

    /// The `spirolorc_ignored` messages reading `source` yields, after checking each is a
    /// warning naming the config file.
    fn ignored(source: &str) -> Vec<String> {
        let value = parse_to_value(source, &ParseOptions::default()).unwrap();
        let (_, diagnostics) = from_value(value, ".spirolorc.jsonc");
        diagnostics
            .into_iter()
            .map(|diagnostic| {
                assert_eq!(diagnostic.code, "spirolorc_ignored");
                assert_eq!(diagnostic.severity, Severity::Warning);
                assert_eq!(diagnostic.file.as_deref(), Some(".spirolorc.jsonc"));
                assert_eq!(diagnostic.span, None);
                diagnostic.message
            })
            .collect()
    }

    #[test]
    fn an_unknown_top_level_key_is_named() {
        assert_eq!(
            ignored(r#"{ "handlers": [], "dataLayers": ["@/api"] }"#),
            [".spirolorc.jsonc: dataLayers is not a key Spirolo reads; it was ignored"]
        );
    }

    #[test]
    fn an_unknown_key_inside_inputs_is_named_with_its_parent() {
        assert_eq!(
            ignored(r#"{ "inputs": { "churn": "churn.numstat", "coverage": "lcov.info" } }"#),
            [".spirolorc.jsonc: inputs.coverage is not a key Spirolo reads; it was ignored"]
        );
    }

    #[test]
    fn a_rule_name_no_rule_has_is_named_and_left_out_of_the_config() {
        let source = r#"{ "rules": { "weak-assertions": "error", "dead-skip": "warn" } }"#;
        assert_eq!(
            ignored(source),
            [r#".spirolorc.jsonc: rules."weak-assertions" names no rule; it was ignored"#]
        );
        let value = parse_to_value(source, &ParseOptions::default()).unwrap();
        let rules = from_value(value, ".spirolorc.jsonc").0.config.rules;
        assert_eq!(rules.keys().collect::<Vec<_>>(), ["dead-skip"]);
    }

    #[test]
    fn a_severity_spirolo_does_not_know_is_named_and_the_rule_keeps_its_default() {
        assert_eq!(
            ignored(
                r#"{ "rules": {
                    "dead-skip": "warning",
                    "weak-assertion": { "severity": "Error", "maxRatio": 0.1 }
                } }"#
            ),
            [
                r#".spirolorc.jsonc: rules."dead-skip" is "warning", not error, warn or info; the rule keeps its default"#,
                r#".spirolorc.jsonc: rules."weak-assertion".severity is "Error", not error, warn or info; the rule keeps its default"#,
            ]
        );
    }

    #[test]
    fn an_unknown_rule_option_is_named_with_its_rule() {
        assert_eq!(
            ignored(
                r#"{ "rules": { "weak-assertion": { "severity": "warn", "max_ratio": 0.1 } } }"#
            ),
            [
                r#".spirolorc.jsonc: rules."weak-assertion".max_ratio is not a key Spirolo reads; it was ignored"#
            ]
        );
    }

    #[test]
    fn a_value_that_is_not_a_list_where_a_list_is_expected_is_named() {
        assert_eq!(
            ignored(r#"{ "handlers": "src/mocks/**", "inputs": { "mutation": null } }"#),
            [
                ".spirolorc.jsonc: handlers is a string, not a list; it was ignored",
                ".spirolorc.jsonc: inputs.mutation is null, not a list; it was ignored",
            ]
        );
    }

    #[test]
    fn a_list_element_that_is_not_a_string_is_named_by_its_index() {
        assert_eq!(
            ignored(r#"{ "claims": ["docs/A.md", 7, "docs/B.md", { "path": "docs/C.md" }] }"#),
            [
                ".spirolorc.jsonc: claims[1] is a number, not a string; it was ignored",
                ".spirolorc.jsonc: claims[3] is an object, not a string; it was ignored",
            ]
        );
    }

    #[test]
    fn an_env_value_that_is_not_a_string_is_named_by_its_variable() {
        assert_eq!(
            ignored(r#"{ "env": { "API_VERSION": "v1", "PORT": 8080 } }"#),
            [".spirolorc.jsonc: env.PORT is a number, not a string; it was ignored"]
        );
    }

    #[test]
    fn a_rule_entry_that_is_neither_a_severity_nor_an_object_is_named() {
        assert_eq!(
            ignored(r#"{ "rules": { "dead-skip": true } }"#),
            [
                r#".spirolorc.jsonc: rules."dead-skip" is a boolean, not a severity or an object; it was ignored"#
            ]
        );
    }

    #[test]
    fn a_max_ratio_that_is_not_a_number_is_named_and_the_rule_keeps_its_default() {
        assert_eq!(
            ignored(r#"{ "rules": { "weak-assertion": { "maxRatio": "0.1" } } }"#),
            [
                r#".spirolorc.jsonc: rules."weak-assertion".maxRatio is a string, not a number; the rule keeps its default"#
            ]
        );
    }

    #[test]
    fn a_value_that_is_not_an_object_where_an_object_is_expected_is_named() {
        assert_eq!(
            ignored(r#"{ "inputs": ["mutation.json"], "env": "API_VERSION=v1", "rules": null }"#),
            [
                ".spirolorc.jsonc: inputs is a list, not an object; it was ignored",
                ".spirolorc.jsonc: env is a string, not an object; it was ignored",
                ".spirolorc.jsonc: rules is null, not an object; it was ignored",
            ]
        );
    }

    #[test]
    fn a_value_that_is_not_a_string_where_a_string_is_expected_is_named() {
        assert_eq!(
            ignored(
                r#"{
                    "inputs": { "churn": ["churn.numstat"] },
                    "rules": { "dead-skip": { "severity": 2 } }
                }"#
            ),
            [
                ".spirolorc.jsonc: inputs.churn is a list, not a string; it was ignored",
                r#".spirolorc.jsonc: rules."dead-skip".severity is a number, not a string; the rule keeps its default"#,
            ]
        );
    }

    #[test]
    fn a_max_ratio_written_as_a_hexadecimal_number_is_named() {
        // JSONC as `jsonc-parser` reads it accepts `0x1`; a ratio cannot be read from it.
        assert_eq!(
            ignored(r#"{ "rules": { "weak-assertion": { "maxRatio": 0x1 } } }"#),
            [
                r#".spirolorc.jsonc: rules."weak-assertion".maxRatio is 0x1, not a decimal number; the rule keeps its default"#
            ]
        );
    }

    #[test]
    fn a_config_that_is_not_an_object_is_named_and_an_empty_one_is_not() {
        assert_eq!(
            ignored(r#"["handlers"]"#),
            [".spirolorc.jsonc: the config is a list, not an object; it was ignored"]
        );
        assert!(ignored("").is_empty());
        assert!(ignored("{}").is_empty());
    }

    #[test]
    fn the_entries_of_one_object_are_named_in_key_order() {
        // The parser hands objects over as hash maps: six keys written in reverse come out in
        // key order by chance once in 720 runs.
        assert_eq!(
            ignored(r#"{ "env": { "F": 6, "E": 5, "D": 4, "C": 3, "B": 2, "A": 1 } }"#),
            ["A", "B", "C", "D", "E", "F"].map(|name| format!(
                ".spirolorc.jsonc: env.{name} is a number, not a string; it was ignored"
            ))
        );
    }
}
