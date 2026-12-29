//! Turning every import specifier into the repo-relative module it names.
//!
//! Resolution runs once, after the whole file set is extracted, because it needs facts
//! the parallel phase cannot have: which `tsconfig` paths and bundler aliases are in
//! play, and which workspace packages exist. It leans on oxc's resolver — the same
//! Node/TypeScript algorithm the runner sees — so a specifier resolves the way the tool
//! being modelled would resolve it.
//!
//! The outcomes for one import, all but the first recorded in the row's `reason`:
//! - resolves to a file inside the project → `resolved` is its repo-relative path;
//! - resolves outside the project (an installed dependency under `node_modules`, or a
//!   file above the root) → left unresolved as `external` / `outside_root`, because
//!   neither is a module we table;
//! - a *relative* specifier the resolver looked for and did not find → left unresolved as
//!   `missing` with an `unresolved_import` diagnostic, because a broken relative import is
//!   a real fault;
//! - a specifier with no file behind it under a `tsconfig` that cannot be loaded, typically
//!   because its `extends` names an uninstalled preset → left unresolved as `unknown`, because
//!   the part that was not read may hold the alias or the `rootDirs` entry that explains it.
//!   The config's own options and the bases that are there still apply, a relative specifier
//!   resolves by its path, and a package the manifests declare is no unknown;
//! - a *relative* specifier that names a directory, when the `package.json` that applies to
//!   the directory is not valid JSON → left unresolved as `unknown`, because its own may name
//!   any file as its `main`, and one above it says what the build puts there. An index is
//!   found under the second, and a file is found under either: they resolve by their path;
//! - a *relative* specifier the resolver failed on for any other reason (an unreadable file)
//!   → left unresolved as `unknown`, because the failure says nothing about the file;
//! - a *relative* specifier that resolves once a React Native platform suffix (`.ios`,
//!   `.android`, `.native`, `.web`) is put before the extension → that file;
//! - a *relative* specifier that lands in a directory its package builds into (`lib/`,
//!   `dist/`, a `main` entry's directory the checkout lacks, a script's `--out-dir`) → left
//!   unresolved as `build_output`, because the build makes the module before the suite runs.
//!
//! An `import(x)` / `require(x)` with a non-literal specifier arrives already `computed`
//! and is not looked up.
//!
//! A Node builtin (`node:fs`, `path`) is left unresolved as `builtin`: no package supplies
//! it and it imports nothing of the project.
//!
//! A bare specifier that resolves to nothing is left unresolved as `unknown_package` with
//! no diagnostic: without the dependency installed it cannot be told apart from an
//! external package, and guessing would only manufacture false diagnostics.
//!
//! A re-export's `Export` row then points at its origin: the resolved path of the
//! `re_export` import with the same specifier, once that import is resolved. A module
//! mock's target (`vi.mock("./db")`) goes through the same resolver from the test file,
//! so a rule can compare the factory against the real module; a relative target that
//! resolves to nothing is an `unresolved_mock` diagnostic, like a broken import.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use oxc_resolver::{
    Alias, AliasValue, ExtendsField, FileMetadata, FileSystem, FileSystemOs, PackageJson,
    Resolution, ResolveError, ResolveOptions, Resolver, ResolverGeneric, TsConfig,
    TsconfigDiscovery,
};

use crate::manifest::Manifest;
use crate::paths::relative_slash;
use crate::{Diagnostic, Import, Model, Severity};

/// Resolve every import in every module, filling `resolved` and appending any
/// `unresolved_import` diagnostics. `manifests` are the packages the walk found, whose
/// names become workspace aliases. Mutates `model` in place; callers sort afterwards.
///
/// Returns the resolver, warm with every tsconfig and package it has read, so the later
/// steps that resolve from the same files — the preset reader, the mock targets — reuse
/// that cache instead of discovering each directory's config again.
pub(crate) fn resolve(model: &mut Model, manifests: &[Manifest]) -> WorkspaceResolver {
    let root = model.root.clone();
    let resolver = WorkspaceResolver::new(&root, manifests);

    let mappers = module_name_mappers(model);
    let mut diagnostics = Vec::new();
    // The tsconfigs the resolver could not load, each once, with the first error it gave.
    let mut unloadable: BTreeMap<String, ResolveError> = BTreeMap::new();
    for module in &mut model.modules {
        let file = root.join(&module.path);
        for import in &mut module.imports {
            // A `computed` import (`import(specifier)`) names no module to look up.
            if import.reason.is_some() {
                continue;
            }
            if let Some(error) = resolver.tsconfig_failure(&file) {
                unloadable
                    .entry(nearest_tsconfig(&root, &module.path))
                    .or_insert(error);
            }
            let result = resolver.resolve_file(&file, &import.specifier);
            let unread_manifest = matches!(result, Err(ResolveError::Json(_)));
            let (mut path, mut why) = classify(&root, &import.specifier, result);
            // React Native's bundler, and jest-expo's resolver, try a platform suffix before
            // the extension: `../default-extension` loads `default-extension.ios.js`.
            if is_relative(&import.specifier) && matches!(why, Some("missing" | "unknown")) {
                if let Some(platform) = PLATFORMS.iter().find_map(|platform| {
                    let suffixed = format!("{}.{platform}", import.specifier);
                    match classify(&root, &suffixed, resolver.resolve_file(&file, &suffixed)) {
                        (Some(found), None) => Some(found),
                        _ => None,
                    }
                }) {
                    path = Some(platform);
                    why = None;
                }
            }
            // Jest loads a bare specifier its `moduleNameMapper` matches from the mapped path
            // (`@scope/(.*)` → `<rootDir>/packages/$1/src`), not from the package's entries.
            if !is_relative(&import.specifier) && matches!(why, Some("unknown_package" | "unknown"))
            {
                if let Some(mapped) =
                    map_module_name(&mappers, &module.path, &import.specifier, |target| {
                        classify(&root, target, resolver.resolve_file(&file, target))
                    })
                {
                    path = Some(mapped);
                    why = None;
                }
            }
            if why == Some("missing")
                && is_build_output(&root, &module.path, &import.specifier, manifests)
            {
                why = Some("build_output");
            }
            import.resolved = path;
            import.reason = why.map(str::to_owned);
            import.unread_manifest = unread_manifest && why == Some("unknown");
            if why == Some("missing") {
                diagnostics.push(unresolved(&module.path, import));
            }
        }
        // The file-scoped module mocks resolve from the same file as its imports do.
        for mock in &mut module.mocks {
            let Some(target) = mock.target.clone() else {
                continue;
            };
            let (path, why) = classify(&root, &target, resolver.resolve_file(&file, &target));
            mock.resolved = path;
            mock.reason = why.map(str::to_owned);
        }
        // So do the modules it loads through the runner's registry (`jest.requireActual`).
        for load in &mut module.loads {
            let (path, why) = classify(
                &root,
                &load.specifier,
                resolver.resolve_file(&file, &load.specifier),
            );
            load.resolved = path;
            load.reason = why.map(str::to_owned);
        }
        // A re-export points at where its origin resolved, through the import row that
        // carries the same specifier.
        for export in &mut module.exports {
            let Some(origin) = &export.origin else {
                continue;
            };
            export.resolved = module
                .imports
                .iter()
                .find(|import| {
                    import.kind == crate::ImportKind::ReExport && &import.specifier == origin
                })
                .and_then(|import| import.resolved.clone());
        }
    }
    model.diagnostics.extend(diagnostics);
    report_unloadable(model, unloadable);
    resolver
}

/// One `tsconfig_unloadable` diagnostic per config the resolver could not load, and an entry in
/// [`Model::tsconfig_faults`] for each that an install does not repair.
fn report_unloadable(model: &mut Model, unloadable: BTreeMap<String, ResolveError>) {
    for (config, error) in unloadable {
        let is_missing_package = is_missing_package(&model.root, &config, &error);
        let wrong = match &error {
            // The `imports` of a package.json, or the files or `exports` of a package that is
            // there, lead nowhere.
            ResolveError::TsconfigNotFound(base) if !base.has_root() && !is_missing_package => {
                format!("{} does not resolve", base.display())
            }
            _ => tsconfig_error(&model.root, &error),
        };
        model.diagnostics.push(Diagnostic {
            code: "tsconfig_unloadable".to_owned(),
            severity: Severity::Warning,
            message: format!(
                "cannot load {config} ({wrong}); an import under it that does not resolve is \
                 left unknown, not missing"
            ),
            file: Some(config.clone()),
            span: None,
        });
        if !is_missing_package {
            model.tsconfig_faults.insert(config, wrong);
        }
    }
}

/// The project's resolver: oxc with every workspace package aliased to its directory, plus
/// the one case an alias cannot express. An alias resolves the package directory through
/// `main`, never through the package's `exports` map, and a failed alias stops resolution
/// before `node_modules` is tried — so a workspace package that declares only `exports`
/// (`"." : "./src/index.ts"`, `"./client": …`) would never resolve, installed or not. When
/// the aliased lookup fails on a workspace package's name, the specifier is resolved again
/// from inside that package, where Node's self-reference applies its `exports` map: the
/// target the package manager's symlink would give the runner.
pub(crate) struct WorkspaceResolver {
    /// oxc with the workspace aliases.
    aliased: Resolver,
    /// The same options and cache without the aliases, for the self-reference retry.
    unaliased: Resolver,
    /// The same options over tsconfigs read without the bases they are missing, built when
    /// the first tsconfig fails to load.
    baseless: OnceLock<ResolverGeneric<WithoutMissingBases>>,
    /// Every workspace package's name and absolute directory, longest name first so a
    /// nested name wins.
    packages: Vec<(String, PathBuf)>,
    /// Every package's absolute directory and the dependencies its manifest declares.
    dependencies: Vec<(PathBuf, BTreeSet<String>)>,
}

impl WorkspaceResolver {
    /// A resolver for the project at `root` whose workspace packages are `manifests`.
    pub(crate) fn new(root: &Path, manifests: &[Manifest]) -> Self {
        let options = options(root, manifests);
        let aliased = Resolver::new(options.clone());
        let unaliased = aliased.clone_with_options(ResolveOptions {
            alias: Vec::new(),
            ..options
        });
        let mut packages: Vec<(String, PathBuf)> = manifests
            .iter()
            .filter_map(|m| Some((m.name.clone()?, root.join(&m.dir))))
            .collect();
        packages.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        Self {
            aliased,
            unaliased,
            baseless: OnceLock::new(),
            packages,
            dependencies: manifests
                .iter()
                .map(|manifest| (root.join(&manifest.dir), manifest.dependencies.clone()))
                .collect(),
        }
    }

    /// The resolver that reads a tsconfig without the bases it is missing.
    fn baseless(&self) -> &ResolverGeneric<WithoutMissingBases> {
        self.baseless.get_or_init(|| {
            let options = self.aliased.options().clone();
            let files = WithoutMissingBases::new(options.yarn_pnp);
            ResolverGeneric::new_with_file_system(files, options)
        })
    }

    /// Why the tsconfig that applies to `file` cannot be loaded, when it cannot.
    fn tsconfig_failure(&self, file: &Path) -> Option<ResolveError> {
        let error = self.aliased.find_tsconfig(file).err()?;
        is_tsconfig_failure(&error).then_some(error)
    }

    /// Resolve `specifier` as an import written in `file` would resolve. Under a tsconfig
    /// that cannot be loaded, the options it states apart from its missing bases apply; when
    /// it cannot be read even so, a specifier that resolves without a tsconfig still does.
    /// Any other fails with the tsconfig's own error, unless the manifests say what it is.
    /// A relative specifier needs no `package.json` above the file it names, so one that is not
    /// valid JSON does not stop it. The one in a directory it names does ([`UNREAD_ENTRY`]).
    pub(crate) fn resolve_file(
        &self,
        file: &Path,
        specifier: &str,
    ) -> Result<Resolution, ResolveError> {
        let mut error = match self.aliased.resolve_file(file, specifier) {
            Ok(resolution) => return Ok(resolution),
            Err(error) => error,
        };
        let is_unread = is_relative(specifier) && matches!(error, ResolveError::Json(_));
        if is_unread || is_tsconfig_failure(&error) {
            let dir = file.parent().unwrap_or(file);
            let found = match self.baseless().resolve_file(file, specifier) {
                Err(error) if is_tsconfig_failure(&error) => {
                    self.baseless().resolve(dir, specifier)
                }
                found => found,
            };
            let found = found
                .and_then(|resolution| unread_entry(resolution.path()).map_or(Ok(resolution), Err));
            match found {
                Ok(resolution) => return Ok(resolution),
                Err(builtin @ ResolveError::Builtin { .. }) => return Err(builtin),
                Err(not_found)
                    if !is_relative(specifier)
                        && (self.declares(file, specifier) || self.states_aliases(file)) =>
                {
                    error = not_found;
                }
                Err(unread @ ResolveError::Json(_)) if is_relative(specifier) => error = unread,
                Err(_) => {}
            }
        }
        let Some(dir) = self.workspace_dir(specifier) else {
            return Err(error);
        };
        self.unaliased.resolve(dir, specifier).map_err(|_| error)
    }

    /// The directory of the workspace package `specifier` names, itself or a path in it.
    fn workspace_dir(&self, specifier: &str) -> Option<&PathBuf> {
        self.packages
            .iter()
            .find(|(name, _)| {
                specifier == name
                    || specifier
                        .strip_prefix(name.as_str())
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .map(|(_, dir)| dir)
    }

    /// Whether `specifier` names an outside package, or the types of one, that a manifest at
    /// or above `file` declares: what it lacks is the install, not a path alias. A workspace
    /// package is not one, since a `paths` entry often points at its source. A module that a
    /// runner, a runtime or a bundler supplies itself needs no declaration.
    fn declares(&self, file: &Path, specifier: &str) -> bool {
        if is_supplied(specifier) {
            return true;
        }
        if self.workspace_dir(specifier).is_some() {
            return false;
        }
        let segments = if specifier.starts_with('@') { 2 } else { 1 };
        let package = specifier
            .split('/')
            .take(segments)
            .collect::<Vec<_>>()
            .join("/");
        let types = format!(
            "@types/{}",
            package.trim_start_matches('@').replace('/', "__")
        );
        self.dependencies.iter().any(|(dir, declared)| {
            file.starts_with(dir) && (declared.contains(&package) || declared.contains(&types))
        })
    }

    /// Whether the tsconfig that applies to `file` states both `baseUrl` and `paths` itself.
    /// They replace a base's, so the base it is missing hides no alias. Options that came from
    /// a base that is there do not count: a later base may replace them.
    fn states_aliases(&self, file: &Path) -> bool {
        let Ok(Some(config)) = self.baseless().find_tsconfig(file) else {
            return false;
        };
        let extends = match &config.extends {
            None => false,
            Some(ExtendsField::Single(_)) => true,
            Some(ExtendsField::Multiple(bases)) => !bases.is_empty(),
        };
        !extends
            && config.compiler_options.base_url.is_some()
            && config.compiler_options.paths.is_some()
    }

    /// The underlying oxc resolver, warm with every config and package read so far.
    pub(crate) const fn oxc(&self) -> &Resolver {
        &self.aliased
    }
}

/// The disk, with each tsconfig read as if it did not extend the bases nothing satisfies: a
/// package only an install provides, a file a build generates. The bases that are there
/// still apply, and so does everything the config states itself. A `package.json` that is not
/// valid JSON reads as one whose entry is [`UNREAD_ENTRY`].
struct WithoutMissingBases {
    disk: FileSystemOs,
    /// Finds an `extends` target the way oxc does: a JSON file, a directory's
    /// `tsconfig.json`, a package's `exports`.
    bases: Resolver,
}

impl WithoutMissingBases {
    /// `source`, the tsconfig at `path`, without the bases it is missing, or `None` when it
    /// misses none or is no tsconfig. Only the fields resolution reads are kept.
    fn without_missing(&self, path: &Path, source: &str) -> Option<String> {
        // `rootDirs` start from the real directory of a symlinked config.
        let real = FileSystem::canonicalize(&self.disk, path).ok()?;
        let config = TsConfig::parse(true, path, &real, source.to_owned()).ok()?;
        let bases = match config.extends? {
            ExtendsField::Single(base) => vec![base],
            ExtendsField::Multiple(bases) => bases,
        };
        let dir = path.parent()?;
        let present: Vec<&String> = bases
            .iter()
            .filter(|base| self.bases.resolve(dir, base).is_ok())
            .collect();
        if present.len() == bases.len() {
            return None;
        }
        let references: Vec<serde_json::Value> = config
            .references
            .iter()
            .map(|reference| serde_json::json!({ "path": reference.path }))
            .collect();
        let options = &config.compiler_options;
        let kept = serde_json::json!({
            "extends": present,
            "files": config.files,
            "include": config.include,
            "exclude": config.exclude,
            "references": references,
            "compilerOptions": {
                "allowJs": options.allow_js,
                "baseUrl": options.base_url,
                "paths": options.paths,
                "rootDirs": options.root_dirs,
            },
        });
        Some(kept.to_string())
    }
}

/// The file that stands for the entry of a directory whose `package.json` is not valid JSON:
/// its `main` may name any file, so an import that loads the entry must not land on an index.
const UNREAD_ENTRY: &str = "package.json.unread-entry";

/// Why the `package.json` at `path` cannot be parsed, when there is one that cannot.
fn unread_manifest(path: &Path) -> Option<ResolveError> {
    let disk = <FileSystemOs as FileSystem>::new(false);
    let source = disk.read(path).ok()?;
    let error = PackageJson::parse(&disk, path.to_owned(), path.to_owned(), source).err()?;
    Some(ResolveError::Json(error))
}

/// Why the entry `path` stands for is not known, when it is an [`UNREAD_ENTRY`].
fn unread_entry(path: &Path) -> Option<ResolveError> {
    if !path.ends_with(UNREAD_ENTRY) {
        return None;
    }
    unread_manifest(&path.with_file_name("package.json"))
}

impl FileSystem for WithoutMissingBases {
    fn new(yarn_pnp: bool) -> Self {
        Self {
            disk: FileSystemOs::new(yarn_pnp),
            bases: Resolver::new(ResolveOptions {
                condition_names: vec!["node".to_owned(), "import".to_owned()],
                extensions: vec![".json".to_owned()],
                main_files: vec!["tsconfig".to_owned()],
                yarn_pnp,
                ..ResolveOptions::default()
            }),
        }
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if path.ends_with("package.json") && unread_manifest(path).is_some() {
            return Ok(format!(r#"{{ "main": "./{UNREAD_ENTRY}" }}"#).into_bytes());
        }
        self.disk.read(path)
    }

    /// The resolver reads a tsconfig, and nothing else, as a string.
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        let source = FileSystem::read_to_string(&self.disk, path)?;
        Ok(self.without_missing(path, &source).unwrap_or(source))
    }

    fn metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        FileSystem::metadata(&self.disk, path)
    }

    /// The first look at every path, so the one that finds an [`UNREAD_ENTRY`].
    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        if unread_entry(path).is_some() {
            return Ok(FileMetadata::new(true, false, false));
        }
        FileSystem::symlink_metadata(&self.disk, path)
    }

    fn read_link(&self, path: &Path) -> Result<PathBuf, ResolveError> {
        FileSystem::read_link(&self.disk, path)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        FileSystem::canonicalize(&self.disk, path)
    }
}

/// Fill `resolved` on every module mock whose target is a specifier, resolving it from
/// the test file the way an import from that file would resolve, through the resolver
/// [`resolve`] returned. Runs after `scope`, so only the cases the runner collects are
/// judged. A file-wide mock is copied onto every case in the file, so resolutions are
/// memoised per (file, target) and a broken relative target is reported once per site,
/// not once per case. Mutates `model` in place; callers sort afterwards.
pub(crate) fn resolve_mocks(model: &mut Model, resolver: &WorkspaceResolver) {
    let root = model.root.clone();
    let mut diagnostics = Vec::new();
    let mut memo: std::collections::HashMap<(String, String), Target> =
        std::collections::HashMap::new();
    let mut reported: std::collections::HashSet<(String, u32)> = std::collections::HashSet::new();
    for case in &mut model.test_cases {
        for mock in &mut case.mocks {
            if mock.kind != crate::MockKind::Module {
                continue;
            }
            let Some(target) = mock.target.clone() else {
                continue;
            };
            let key = (case.file.clone(), target.clone());
            let answer = memo.entry(key).or_insert_with(|| {
                let file = root.join(&case.file);
                classify(&root, &target, resolver.resolve_file(&file, &target))
            });
            mock.resolved.clone_from(&answer.0);
            mock.reason = answer.1.map(str::to_owned);
            if answer.0.is_none()
                && is_relative(&target)
                && reported.insert((case.file.clone(), mock.span.start))
            {
                diagnostics.push(Diagnostic {
                    code: "unresolved_mock".to_owned(),
                    severity: Severity::Warning,
                    file: Some(case.file.clone()),
                    span: Some(mock.span),
                    message: format!("cannot resolve mocked module {target}"),
                });
            }
        }
    }
    model.diagnostics.extend(diagnostics);
}

/// The `unresolved_import` diagnostic for an import that points into the project but has
/// no file behind it: a broken relative specifier or a dead alias target.
/// A resolved repo-relative path, or `None` and the reason it has none.
type Target = (Option<String>, Option<&'static str>);

/// Where a specifier leads, from one resolver answer: the repo-relative path of the project
/// module it names, or `None` and why (the `reason` vocabulary of an [`Import`] row).
fn classify(root: &Path, specifier: &str, result: Result<Resolution, ResolveError>) -> Target {
    match result {
        // Inside the project: table it. Under a `node_modules` (installed, or a package
        // manager's store inside the repo): external, leave it.
        Ok(resolution) => match relative_slash(root, resolution.path()) {
            Some(spelling) if is_installed(&spelling) => (None, Some("external")),
            Some(spelling) => (Some(spelling), None),
            None => (None, Some("outside_root")),
        },
        // Node's own modules (`node:fs`, `path`): no package supplies them.
        Err(ResolveError::Builtin { .. }) => (None, Some("builtin")),
        Err(error) if is_relative(specifier) && is_not_found(&error) => (None, Some("missing")),
        // Any other failure on a relative specifier (an unreadable file), and a tsconfig that
        // cannot be loaded whatever the specifier (its base may hold the alias), says nothing
        // about whether the module is there: unknown, never missing.
        Err(error) if is_relative(specifier) || is_tsconfig_failure(&error) => {
            (None, Some("unknown"))
        }
        // A bare specifier that did not resolve is treated as an uninstalled external
        // dependency, not a fault: a reason, no diagnostic.
        Err(_) => (None, Some("unknown_package")),
    }
}

/// One Jest config's `moduleNameMapper`: the repo-relative `rootDir` it applies under, its
/// absolute spelling for `<rootDir>`, and each compiled pattern with its mapped paths.
type Mapper = (String, String, Vec<(regex::Regex, Vec<String>)>);

/// The `moduleNameMapper` of every Jest config, deepest `rootDir` first so the config
/// nearest a file maps it. A pattern the regex engine cannot compile is left out.
fn module_name_mappers(model: &Model) -> Vec<Mapper> {
    let mut mappers: Vec<Mapper> = model
        .gates
        .iter()
        .filter(|gate| gate.tool == crate::GateTool::Jest && !gate.module_name_mapper.is_empty())
        .map(|gate| {
            let dir = gate.collection_root.clone().unwrap_or_else(|| {
                gate.source
                    .rsplit_once('/')
                    .map_or(String::new(), |(dir, _)| dir.to_owned())
            });
            let spelling = model.root.join(&dir).to_string_lossy().into_owned();
            let patterns = gate
                .module_name_mapper
                .iter()
                .filter_map(|(pattern, targets)| {
                    Some((regex::Regex::new(pattern).ok()?, targets.clone()))
                })
                .collect();
            (dir, spelling, patterns)
        })
        .collect();
    mappers.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    mappers
}

/// The project module a bare `specifier` written in `file` maps to under the nearest Jest
/// config whose `rootDir` holds the file: the first pattern that matches decides, and the
/// first of its paths that `resolve` finds in the project is the module.
fn map_module_name(
    mappers: &[Mapper],
    file: &str,
    specifier: &str,
    resolve: impl Fn(&str) -> Target,
) -> Option<String> {
    let (_, root_dir, patterns) = mappers.iter().find(|(dir, ..)| {
        dir.is_empty()
            || file
                .strip_prefix(dir.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    })?;
    let (pattern, targets) = patterns
        .iter()
        .find(|(pattern, _)| pattern.is_match(specifier))?;
    let captures = pattern.captures(specifier)?;
    targets.iter().find_map(|target| {
        let mut mapped = target.replace("<rootDir>", root_dir);
        for group in (1..captures.len()).rev() {
            let text = captures.get(group).map_or("", |found| found.as_str());
            mapped = mapped.replace(&format!("${group}"), text);
        }
        match resolve(&mapped) {
            (Some(found), None) => Some(found),
            _ => None,
        }
    })
}

/// The React Native platform suffixes a module may carry before its extension.
pub const PLATFORMS: [&str; 4] = ["ios", "android", "native", "web"];

/// Whether a relative specifier that resolved to nothing lands in a directory its package
/// builds into, so the module exists wherever the suite runs after the build: the first
/// directory of a `main` / `module` / `types` / `exports` entry the checkout does not have,
/// the `--out-dir` / `--outDir` / `-d` of a script, or a gitignored `lib/` or `dist/` beside
/// the `package.json`. An entry directory the checkout has (`main: src/index.js`) or a
/// `lib/` the repo commits is source, so a file missing from it was deleted, not left
/// unbuilt.
fn is_build_output(root: &Path, file: &str, specifier: &str, manifests: &[Manifest]) -> bool {
    let dir = file.rfind('/').map_or("", |slash| &file[..slash]);
    let Some(target) = crate::paths::join_relative(dir, specifier) else {
        return false;
    };
    let Some(manifest) = manifests
        .iter()
        .filter(|manifest| {
            manifest.dir.is_empty()
                || target
                    .strip_prefix(&manifest.dir)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
        .max_by_key(|manifest| manifest.dir.len())
    else {
        return false;
    };
    let inside = if manifest.dir.is_empty() {
        target.as_str()
    } else {
        &target[manifest.dir.len() + 1..]
    };
    let Some(first) = inside.split('/').next().filter(|first| !first.is_empty()) else {
        return false;
    };
    let entry_dirs = manifest.entries.iter().filter_map(|entry| {
        let entry = entry.trim_start_matches("./");
        entry.split_once('/').map(|(dir, _)| dir)
    });
    let out_dirs = manifest.scripts.iter().flat_map(|script| {
        let words: Vec<&str> = script.split_whitespace().collect();
        words
            .windows(2)
            .filter(|pair| matches!(pair[0], "--out-dir" | "--outDir" | "-d"))
            .map(|pair| pair[1].trim_start_matches("./").trim_end_matches('/'))
            .collect::<Vec<_>>()
    });
    let package = Path::new(&manifest.dir);
    (["lib", "dist"].contains(&first) && is_gitignored(root, &package.join(first)))
        || (entry_dirs.into_iter().any(|dir| dir == first)
            && !root.join(&manifest.dir).join(first).is_dir())
        || out_dirs.into_iter().any(|dir| dir == first)
}

/// Whether the repo-relative directory `dir` is ignored by the `.gitignore` files from the
/// root down to it, the deepest one that matches deciding.
fn is_gitignored(root: &Path, dir: &Path) -> bool {
    dir.ancestors()
        .find_map(|base| {
            let ignores = root.join(base).join(".gitignore");
            if !ignores.is_file() {
                return None;
            }
            let mut builder = ignore::gitignore::GitignoreBuilder::new(root.join(base));
            builder.add(ignores);
            let matcher = builder.build().ok()?;
            match matcher.matched_path_or_any_parents(root.join(dir), true) {
                ignore::Match::None => None,
                found => Some(found.is_ignore()),
            }
        })
        .unwrap_or(false)
}

fn unresolved(file: &str, import: &Import) -> Diagnostic {
    Diagnostic {
        code: "unresolved_import".to_owned(),
        severity: Severity::Warning,
        file: Some(file.to_owned()),
        span: Some(import.span),
        message: format!("cannot resolve import {}", import.specifier),
    }
}

/// Whether a repo-relative path lies under a `node_modules` directory — an installed
/// dependency, not a module of the project.
fn is_installed(spelling: &str) -> bool {
    spelling.split('/').any(|segment| segment == "node_modules")
}

/// Whether the resolver looked and found nothing — the only failure that says the module
/// is not there. A dead alias target and an extension-aliased specifier with no file behind
/// any of its extensions are not-found too.
const fn is_not_found(error: &ResolveError) -> bool {
    matches!(
        error,
        ResolveError::NotFound(_)
            | ResolveError::MatchedAliasNotFound(..)
            | ResolveError::ExtensionAlias(..)
    )
}

/// Whether the resolver failed on the file's tsconfig rather than on the specifier: an
/// `extends` it cannot find (a preset only an install provides), a config it cannot parse,
/// a circular or self reference.
const fn is_tsconfig_failure(error: &ResolveError) -> bool {
    matches!(
        error,
        ResolveError::TsconfigNotFound(_)
            | ResolveError::TsconfigLoadFailed { .. }
            | ResolveError::TsconfigCircularExtend(_)
            | ResolveError::TsconfigSelfReference(_)
    )
}

/// What is wrong with the tsconfig the resolver failed on, for a reader of the diagnostic.
fn tsconfig_error(root: &Path, error: &ResolveError) -> String {
    let name =
        |path: &Path| relative_slash(root, path).unwrap_or_else(|| path.display().to_string());
    match error {
        ResolveError::TsconfigNotFound(path) if path.has_root() => {
            // A directory stands for the tsconfig.json in it.
            let file = if is_directory(path) {
                "tsconfig.json"
            } else {
                ""
            };
            format!("{} does not exist", name(&path.join(file)))
        }
        ResolveError::TsconfigLoadFailed { path, source } => match &**source {
            ResolveError::Json(json) => syntax_error_line(path, json.line, json.column)
                .map_or_else(
                    || format!("invalid key or value in {}", name(path)),
                    |line| format!("syntax error in {} at line {line}", name(path)),
                ),
            _ => format!("cannot read {}", name(path)),
        },
        ResolveError::TsconfigCircularExtend(chain) => {
            let chain: Vec<String> = chain.paths().iter().map(|path| name(path)).collect();
            format!("circular extends: {}", chain.join(" -> "))
        }
        ResolveError::TsconfigSelfReference(path) => format!("{} references itself", name(path)),
        _ => error.to_string(),
    }
}

/// Whether the tsconfig `config` failed for want of a package it extends, which an install
/// supplies: a bare specifier or a path into `node_modules`, of a package that is not there. A
/// file that an installed package does not have, any other path, or a subpath import
/// (`#config`) is not one.
fn is_missing_package(root: &Path, config: &str, error: &ResolveError) -> bool {
    let ResolveError::TsconfigNotFound(base) = error else {
        return false;
    };
    let is_installed = |modules: &Path, base: &Path| {
        let names = if base.to_string_lossy().starts_with('@') {
            2
        } else {
            1
        };
        let package: PathBuf = base.components().take(names).collect();
        is_directory(&modules.join(package))
    };
    if base.has_root() {
        return base
            .ancestors()
            .find(|dir| dir.ends_with("node_modules"))
            .and_then(|modules| Some((modules, base.strip_prefix(modules).ok()?)))
            .is_some_and(|(modules, base)| !is_installed(modules, base));
    }
    !base.to_string_lossy().starts_with('#')
        && !root
            .join(config)
            .ancestors()
            .skip(1)
            .take_while(|dir| dir.starts_with(root))
            .any(|dir| is_installed(&dir.join("node_modules"), base))
}

/// Whether a directory is at `path`.
fn is_directory(path: &Path) -> bool {
    let disk = <FileSystemOs as FileSystem>::new(false);
    FileSystem::metadata(&disk, path).is_ok_and(FileMetadata::is_dir)
}

/// The line of the syntax error the resolver's parser met at `line` and `column` of the
/// tsconfig at `path`, or `None` when the file is well formed up to a key or a value no
/// tsconfig has there: the parser gives the place it stopped at, which can be after that one.
fn syntax_error_line(path: &Path, line: usize, column: usize) -> Option<usize> {
    let disk = <FileSystemOs as FileSystem>::new(false);
    let Ok(source) = FileSystem::read_to_string(&disk, path) else {
        return Some(line);
    };
    if TsConfig::parse(true, path, path, source.clone()).is_err_and(|error| error.is_data()) {
        return None;
    }
    // The parser reads the file with its comments blanked, the line breaks of a block comment
    // included. A string or a line comment that holds `/*` opens none.
    let tokens = regex::Regex::new(r#"(?s)"(?:\\.|[^"\\])*"|(?://|#)[^\n]*|/\*.*?\*/"#).ok()?;
    let read = tokens.replace_all(&source, |token: &regex::Captures<'_>| {
        if token[0].starts_with("/*") {
            token[0].replace('\n', " ")
        } else {
            token[0].to_owned()
        }
    });
    let before: usize = read
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum();
    // The place is after the last byte read, which is the line break itself at a column of 0.
    let last = (before + column).saturating_sub(1).min(source.len());
    let breaks = source.bytes().take(last).filter(|byte| *byte == b'\n');
    Some(breaks.count() + 1)
}

/// The repo-relative `tsconfig.json` nearest above `module`, the one auto discovery
/// applies to it. oxc names only the preset it could not find, never the config that
/// extends it; with no config on disk the module itself stands in.
fn nearest_tsconfig(root: &Path, module: &str) -> String {
    Path::new(module)
        .ancestors()
        .skip(1)
        .map(|dir| dir.join("tsconfig.json"))
        .find(|config| root.join(config).is_file())
        .and_then(|config| config.to_str().map(|spelling| spelling.replace('\\', "/")))
        .unwrap_or_else(|| module.to_owned())
}

/// A specifier the resolver must be able to satisfy from the tree alone.
fn is_relative(specifier: &str) -> bool {
    specifier.starts_with("./")
        || specifier.starts_with("../")
        || specifier == "."
        || specifier == ".."
}

/// Whether `specifier` names a module no manifest declares under that name and no path alias
/// stands for: Jest's own API, or a module behind a scheme (`bun:test`, `astro:content`).
fn is_supplied(specifier: &str) -> bool {
    specifier == "@jest/globals"
        || specifier.split_once(':').is_some_and(|(scheme, _)| {
            !scheme.is_empty() && scheme.bytes().all(|byte| byte.is_ascii_alphabetic())
        })
}

/// Resolver options tuned for a TypeScript/JavaScript test suite: every dialect
/// extension, `tsconfig` `paths`/`baseUrl` discovered per file, workspace packages
/// aliased to their directories, and Yarn `PnP` enabled.
///
/// Shared with [`crate::presets`], which follows a config's imported preset through the
/// same resolver the model uses everywhere else, so a preset specifier resolves the way
/// the runner would resolve it.
pub(crate) fn options(root: &Path, manifests: &[Manifest]) -> ResolveOptions {
    let mut options = ResolveOptions {
        // Auto discovers the nearest tsconfig/jsconfig from each importing file, so a
        // per-package config in a monorepo applies to that package's files.
        tsconfig: Some(TsconfigDiscovery::Auto),
        alias: workspace_aliases(root, manifests),
        extensions: [
            ".ts", ".tsx", ".d.ts", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".json",
        ]
        .iter()
        .map(|extension| (*extension).to_owned())
        .collect(),
        // TypeScript ESM writes the runtime extension in the specifier — `import './x.js'`
        // for `x.ts` — so a `.js`/`.mjs`/`.cjs`/`.jsx` import must try the TS source first,
        // the way `tsc`, Vite and Vitest do. Without this a whole ESM package's relative
        // imports read as unresolved.
        extension_alias: [
            (".js", vec![".ts", ".tsx", ".js", ".jsx"]),
            (".mjs", vec![".mts", ".mjs"]),
            (".cjs", vec![".cts", ".cjs"]),
            (".jsx", vec![".tsx", ".jsx"]),
        ]
        .into_iter()
        .map(|(extension, targets)| {
            (
                extension.to_owned(),
                targets.into_iter().map(str::to_owned).collect(),
            )
        })
        .collect(),
        // A workspace package's entry is usually its `module` (ESM) then `main`.
        main_fields: vec!["module".to_owned(), "main".to_owned()],
        // `fs` and `node:fs` answer as Node builtins, never as an uninstalled package.
        builtin_modules: true,
        condition_names: ["import", "require", "default", "node", "types"]
            .iter()
            .map(|condition| (*condition).to_owned())
            .collect(),
        ..ResolveOptions::default()
    };
    // Yarn Plug'n'Play resolution, only for a project that ships a manifest: with the
    // flag on and no `.pnp.cjs` to read, the resolver fails every bare specifier — the
    // whole workspace alias table would be dead — instead of falling back to
    // `node_modules`.
    options.yarn_pnp = root.join(".pnp.cjs").is_file() || root.join(".pnp.js").is_file();
    options
}

/// Map every workspace package's name to its directory, so a cross-package import like
/// `@scope/pkg-b` resolves the way the package manager's symlink would make it.
///
/// The packages are the `package.json` files the walk found, so a manifest under a
/// `.gitignore`d or skipped directory is no alias — the same tree the tables describe.
/// A package with no `name` contributes no alias. Manifests arrive in path order, and a
/// stable sort by name keeps that order among duplicates, so the resolver — which takes
/// the first matching alias — sees the same table on every run.
fn workspace_aliases(root: &Path, manifests: &[Manifest]) -> Alias {
    let mut aliases: Vec<(String, Vec<AliasValue>)> = manifests
        .iter()
        .filter_map(|manifest| {
            let name = manifest.name.clone()?;
            let dir = root.join(&manifest.dir);
            let spelling = dir.to_str()?.to_owned();
            Some((name, vec![AliasValue::Path(spelling)]))
        })
        .collect();
    aliases.sort_by(|a, b| a.0.cmp(&b.0));
    aliases
}
