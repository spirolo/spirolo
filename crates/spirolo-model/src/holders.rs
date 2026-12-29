//! Which named code each part of a file is written in, and which names each one references:
//! the raw material `flake-candidate` follows from a test into a test-only module, so that a
//! mechanism in a helper's method counts only for the tests whose code calls into it.
//!
//! **Enclosing code.** Each function is named by its own identifier or by what it is bound
//! to (see [`Enclosing`]); a class's constructor and instance field initialisers by the
//! class. A function with no name takes its enclosing function's, and at module scope the
//! name of the declarator whose initialiser holds it. At module scope, a callback passed to a
//! hook (`beforeEach(() => …)`) or a module mock (`vi.mock(…, () => …)`), and an immediately
//! invoked function, run at load and count as module scope; any other unnamed callback there
//! is [`Enclosing::Anonymous`].
//!
//! **Names.** Every identifier reference and every member property (`this.search`,
//! `provider.getById`, `this['search']`), each under the innermost enclosing code, and with
//! its byte offset. A reference to an import also names what the import names in its
//! module (`makeId` for `import { makeId as id }`, `default` for a default import), and a
//! renamed destructuring names the property it takes (`search` in `{ search: s }`). A call
//! through a computed member whose key is not a literal (`this[k]()`), or an iteration of an
//! import's values (`Object.values(mock)`), names [`FlakeNames::DYNAMIC`]: the code may call
//! anything. A default export is named `default`, or links `default` to the name it
//! declares; a renaming export (`export { a as b }`) links the exported name to the local.
//! Export lists name nothing at module scope: exporting a function does not run it. Names
//! are kept as written: the graph is by name, never by binding.
//!
//! **Expectations.** Every `expect(…)` chain a named function writes, by that name, reduced
//! to its matcher, its negation and its first argument, so a rule can tell what a helper
//! asserts without re-reading it. A Chai chain also gives each property it reads
//! (`to.exist` in `expect(x).to.exist.and.equal(y)`), since Chai checks each in turn.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    Argument, ArrowFunctionExpression, AssignmentExpression, AssignmentTarget, BindingPattern,
    BindingProperty, CallExpression, Class, ComputedMemberExpression, ExportDefaultDeclaration,
    ExportDefaultDeclarationKind, ExportNamedDeclaration, Expression, Function,
    IdentifierReference, ImportDeclarationSpecifier, MethodDefinition, MethodDefinitionKind,
    ObjectMethodProperty, ObjectProperty, Program, PropertyDefinition, Statement,
    StaticMemberExpression, VariableDeclarator,
};
use oxc_ast_visit::{walk, Visit};
use oxc_span::GetSpan;
use oxc_syntax::scope::ScopeFlags;

use crate::flake::hook_of;
use crate::property_key::{literal_name, static_name};
use crate::{Enclosing, Expectation, FlakeNames};

/// A file's enclosing-code ranges and its names.
pub(crate) struct Holders {
    /// Each function (or class initialiser) range with the code it is, in walk order, so a
    /// range nested in another comes after it.
    ranges: Vec<(u32, u32, Enclosing)>,
    /// The file's names, by enclosing code, with their offsets.
    pub names: FlakeNames,
}

impl Holders {
    /// The code the byte at `offset` is written in: the innermost range holding it, or
    /// module scope.
    pub(crate) fn enclosing(&self, offset: u32) -> Enclosing {
        self.ranges
            .iter()
            .filter(|(start, end, _)| *start <= offset && offset < *end)
            .max_by_key(|(start, _, _)| *start)
            .map_or(Enclosing::Module, |(_, _, enclosing)| enclosing.clone())
    }
}

/// Walk `program` and record its enclosing-code ranges, names and expectations.
pub(crate) fn collect(path: &str, source: &str, program: &Program<'_>) -> Holders {
    let mut walker = Walker {
        source,
        current: Enclosing::Module,
        pending: None,
        declarator: None,
        classes: Vec::new(),
        link: None,
        at_load: HashSet::new(),
        imports: imports(program),
        holders: Holders {
            ranges: Vec::new(),
            names: FlakeNames {
                file: path.to_owned(),
                ..FlakeNames::default()
            },
        },
    };
    walker.visit_program(program);
    walker.holders
}

struct Walker<'s> {
    /// The file's source text, for an expectation's argument.
    source: &'s str,
    /// The code being walked.
    current: Enclosing,
    /// The name the next function or class takes from what it is bound to.
    pending: Option<String>,
    /// At module scope, the declarator whose initialiser is being walked.
    declarator: Option<String>,
    /// The enclosing classes' codes, innermost last.
    classes: Vec<Enclosing>,
    /// The object of the member just visited: when it is a member, a link of a chain that is
    /// already read.
    link: Option<oxc_span::Span>,
    /// The starts of module-scope callbacks that run at load.
    at_load: HashSet<u32>,
    /// Each import's local name, with what it names in its module (`None` for a namespace).
    imports: HashMap<String, Option<String>>,
    holders: Holders,
}

/// Each import's local name, with the name it imports: the imported name, `default` for a
/// default import, `None` for a namespace import.
fn imports(program: &Program<'_>) -> HashMap<String, Option<String>> {
    let mut imports = HashMap::new();
    for statement in &program.body {
        let Statement::ImportDeclaration(declaration) = statement else {
            continue;
        };
        for specifier in declaration.specifiers.iter().flatten() {
            let (local, imported) = match specifier {
                ImportDeclarationSpecifier::ImportSpecifier(s) => {
                    (&s.local, Some(s.imported.name().to_string()))
                }
                ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                    (&s.local, Some("default".to_owned()))
                }
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => (&s.local, None),
            };
            imports.insert(local.name.to_string(), imported);
        }
    }
    imports
}

impl Walker<'_> {
    /// Whether `call` may call anything: through a computed member whose key is not a
    /// literal (`this[k]()`), or over an import's values (`Object.values(mock)`).
    fn dynamic(&self, call: &CallExpression<'_>) -> bool {
        match call.callee.get_inner_expression() {
            Expression::ComputedMemberExpression(member) => {
                literal_key(&member.expression).is_none()
            }
            Expression::StaticMemberExpression(member) => {
                matches!(member.property.name.as_str(), "values" | "entries")
                    && matches!(member.object.get_inner_expression(),
                        Expression::Identifier(id) if id.name == "Object")
                    && call.arguments.first().and_then(Argument::as_expression).is_some_and(
                        |argument| matches!(argument.get_inner_expression(),
                            Expression::Identifier(id) if self.imports.contains_key(id.name.as_str())),
                    )
            }
            _ => false,
        }
    }

    /// The code an unnamed function starting at `start` is.
    fn unnamed(&self, start: u32) -> Enclosing {
        match &self.current {
            Enclosing::Module if self.at_load.contains(&start) => Enclosing::Module,
            Enclosing::Module => self
                .declarator
                .clone()
                .map_or(Enclosing::Anonymous, Enclosing::Named),
            other => other.clone(),
        }
    }

    /// Walk a range of code that is `enclosing`.
    fn enter(&mut self, start: u32, end: u32, enclosing: Enclosing, walk: impl FnOnce(&mut Self)) {
        self.holders.ranges.push((start, end, enclosing.clone()));
        let current = std::mem::replace(&mut self.current, enclosing);
        let declarator = self.declarator.take();
        walk(self);
        self.current = current;
        self.declarator = declarator;
    }

    /// Record a reference to `name` at `offset` under the current code.
    fn name(&mut self, offset: u32, name: &str) {
        self.holders
            .names
            .calls
            .entry(self.current.clone())
            .or_default()
            .insert(name.to_owned());
        self.holders.names.uses.push((offset, name.to_owned()));
    }

    /// Record an expectation the current code writes, when that code has a name.
    fn expects(&mut self, expectation: Expectation) {
        if let Enclosing::Named(name) = &self.current {
            self.holders
                .names
                .expects
                .entry(name.clone())
                .or_default()
                .insert(expectation);
        }
    }

    /// Link the named code `from` to `to`, as though it referenced it.
    fn link(&mut self, from: &str, to: &str) {
        self.holders
            .names
            .calls
            .entry(Enclosing::Named(from.to_owned()))
            .or_default()
            .insert(to.to_owned());
    }

    /// The code a class's constructor and instance initialisers are: the innermost class.
    fn class(&self) -> Enclosing {
        self.classes.last().cloned().unwrap_or(Enclosing::Anonymous)
    }
}

/// Whether `expr` is a function or class a binding can name.
fn is_nameable(expr: &Expression<'_>) -> bool {
    matches!(
        expr.get_inner_expression(),
        Expression::FunctionExpression(_)
            | Expression::ArrowFunctionExpression(_)
            | Expression::ClassExpression(_)
    )
}

/// The name a computed key spells as a literal: `'search'`, or a template with no
/// substitution.
fn literal_key(key: &Expression<'_>) -> Option<String> {
    match key.get_inner_expression() {
        Expression::StringLiteral(literal) => literal.value.as_str().map(str::to_owned),
        Expression::TemplateLiteral(template) if template.expressions.is_empty() => template
            .quasis
            .first()
            .and_then(|quasi| quasi.value.cooked?.as_str())
            .map(str::to_owned),
        _ => None,
    }
}

/// The `expect` chain `call` closes, if it is one: a matcher called on a member chain whose
/// root is an `expect(…)` call, or `expectTypeOf`, `expect.soft`, `expect.poll` or
/// `expect.element`, negated by any `.not` on the way down. The inner `expect(subject)` call is
/// no chain of its own (its callee is no member), so a chain counts once.
fn expectation_of(source: &str, call: &CallExpression<'_>) -> Option<Expectation> {
    let Expression::StaticMemberExpression(matcher) = call.callee.get_inner_expression() else {
        return None;
    };
    let (root, negated) = expect_root(&matcher.object)?;
    if !opens_expect(&root.callee) {
        return None;
    }
    let argument = call.arguments.first().and_then(|argument| {
        let span = argument.span();
        source.get(span.start as usize..span.end as usize)
    });
    Some(Expectation {
        matcher: matcher.property.name.to_string(),
        negated,
        argument: argument.map(str::to_owned),
    })
}

/// The call a member chain is rooted in, reached through static members only, and whether a
/// `.not` link sits on the way down: a second one leaves the chain negated.
fn expect_root<'e, 'a>(object: &'e Expression<'a>) -> Option<(&'e CallExpression<'a>, bool)> {
    let mut negated = false;
    let mut node = object;
    loop {
        match node.get_inner_expression() {
            Expression::StaticMemberExpression(member) => {
                negated |= member.property.name == "not";
                node = &member.object;
            }
            Expression::CallExpression(root) => return Some((root, negated)),
            _ => return None,
        }
    }
}

/// The links of a Chai chain that assert nothing when they end it: the language chains, the
/// flags (`always` is sinon-chai's, `eventually` chai-as-promised's, `rendered` and
/// `trimmed` chai-dom's), and the `resolves` / `rejects` of a Jest-style chain. Sorted.
const CHAI_LINKS: &[&str] = &[
    "a",
    "all",
    "also",
    "always",
    "an",
    "and",
    "any",
    "at",
    "be",
    "been",
    "but",
    "contain",
    "contains",
    "deep",
    "does",
    "eventually",
    "has",
    "have",
    "include",
    "includes",
    "is",
    "itself",
    "length",
    "lengthOf",
    "nested",
    "not",
    "of",
    "ordered",
    "own",
    "rejects",
    "rendered",
    "resolves",
    "same",
    "still",
    "that",
    "to",
    "trimmed",
    "which",
    "with",
];

/// The assertions of Chai and chai-dom that check something only when called: an uncalled
/// `expect(f).to.throw` passes whatever `f` does. Sorted.
const CHAI_METHODS: &[&str] = &[
    "Throw",
    "above",
    "approximately",
    "attr",
    "attribute",
    "below",
    "by",
    "change",
    "changes",
    "class",
    "closeTo",
    "containSubset",
    "decrease",
    "decreases",
    "descendant",
    "descendants",
    "eq",
    "eql",
    "eqls",
    "equal",
    "equals",
    "greaterThan",
    "greaterThanOrEqual",
    "gt",
    "gte",
    "haveOwnProperty",
    "haveOwnPropertyDescriptor",
    "html",
    "id",
    "increase",
    "increases",
    "instanceOf",
    "instanceof",
    "key",
    "keys",
    "least",
    "lessThan",
    "lessThanOrEqual",
    "lt",
    "lte",
    "match",
    "matches",
    "members",
    "most",
    "oneOf",
    "ownProperty",
    "ownPropertyDescriptor",
    "property",
    "respondTo",
    "respondsTo",
    "satisfies",
    "satisfy",
    "string",
    "style",
    "tagName",
    "text",
    "throw",
    "throws",
    "value",
    "within",
];

/// Whether a member name that ends an `expect` chain without a call is a Chai property
/// assertion: any name but a [link](CHAI_LINKS), a [method](CHAI_METHODS) or a Jest-style
/// matcher someone forgot to call (`toBeNull`). A plugin's own properties count, so no list
/// of them is kept.
fn is_chai_property(name: &str) -> bool {
    let uncalled_matcher = name
        .strip_prefix("to")
        .is_some_and(|rest| rest.starts_with(char::is_uppercase));
    !uncalled_matcher
        && CHAI_LINKS.binary_search(&name).is_err()
        && CHAI_METHODS.binary_search(&name).is_err()
}

impl Expectation {
    /// The Chai property assertion `member` ends in (`expect(x).to.not.exist`,
    /// `expect(x).to.be.null`), with its `expect(…)` call: a chain that asserts by reading
    /// its last property. `None` for a member that is no such chain. A member that is the
    /// callee of a call, or a link of a longer chain, reads the same: a caller that counts
    /// chains leaves those out.
    #[must_use]
    pub fn of_property<'e, 'a>(
        member: &'e StaticMemberExpression<'a>,
    ) -> Option<(Self, &'e CallExpression<'a>)> {
        let name = member.property.name.as_str();
        let (root, negated) = expect_root(&member.object)?;
        (opens_expect(&root.callee) && is_chai_property(name))
            .then(|| (Self::property(name, negated), root))
    }

    /// Every property assertion of the chain `member` ends: Chai checks each in turn, so
    /// `expect(x).to.exist.and.not.be.empty` holds two.
    fn properties_of(member: &StaticMemberExpression<'_>) -> Vec<Self> {
        if !expect_root(&member.object).is_some_and(|(root, _)| opens_expect(&root.callee)) {
            return Vec::new();
        }
        let mut names = vec![member.property.name.as_str()];
        let mut node = &member.object;
        while let Expression::StaticMemberExpression(link) = node.get_inner_expression() {
            names.push(link.property.name.as_str());
            node = &link.object;
        }
        let mut negated = false;
        let mut properties = Vec::new();
        for name in names.into_iter().rev() {
            negated |= name == "not";
            if is_chai_property(name) {
                properties.push(Self::property(name, negated));
            }
        }
        properties
    }

    /// The expectation a property named `name` writes.
    fn property(name: &str, negated: bool) -> Self {
        Self {
            matcher: name.to_owned(),
            negated,
            argument: None,
        }
    }
}

/// Whether a callee opens an assertion chain: `expect`, `expectTypeOf`, or `expect.soft`,
/// `expect.poll` or `expect.element`.
fn opens_expect(callee: &Expression<'_>) -> bool {
    match callee.get_inner_expression() {
        Expression::Identifier(id) => id.name == "expect" || id.name == "expectTypeOf",
        Expression::StaticMemberExpression(member) => {
            matches!(member.property.name.as_str(), "soft" | "poll" | "element")
                && matches!(member.object.get_inner_expression(),
                    Expression::Identifier(object) if object.name == "expect")
        }
        _ => false,
    }
}

/// Whether `call`, at module scope, runs the callbacks it is passed at load: a hook, a
/// `vi`/`jest` module mock, or an immediately invoked function.
fn runs_at_load(call: &CallExpression<'_>) -> bool {
    let callee = call.callee.get_inner_expression();
    hook_of(callee).is_some()
        || matches!(
            callee,
            Expression::FunctionExpression(_) | Expression::ArrowFunctionExpression(_)
        )
        || matches!(callee, Expression::StaticMemberExpression(member)
            if matches!(member.property.name.as_str(), "mock" | "doMock" | "unstable_mockModule")
                && matches!(member.object.get_inner_expression(),
                    Expression::Identifier(id) if id.name == "vi" || id.name == "jest"))
}

impl<'a> Visit<'a> for Walker<'_> {
    fn visit_function(&mut self, func: &Function<'a>, flags: ScopeFlags) {
        let named = self
            .pending
            .take()
            .or_else(|| func.id.as_ref().map(|id| id.name.to_string()));
        let enclosing = named.map_or_else(|| self.unnamed(func.span.start), Enclosing::Named);
        self.enter(func.span.start, func.span.end, enclosing, |walker| {
            walk::walk_function(walker, func, flags);
        });
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        let enclosing = self
            .pending
            .take()
            .map_or_else(|| self.unnamed(arrow.span.start), Enclosing::Named);
        self.enter(arrow.span.start, arrow.span.end, enclosing, |walker| {
            walk::walk_arrow_function_expression(walker, arrow);
        });
    }

    fn visit_class(&mut self, class: &Class<'a>) {
        let named = self
            .pending
            .take()
            .or_else(|| class.id.as_ref().map(|id| id.name.to_string()));
        let enclosing = named.map_or_else(|| self.unnamed(class.span.start), Enclosing::Named);
        self.classes.push(enclosing);
        walk::walk_class(self, class);
        self.classes.pop();
    }

    fn visit_method_definition(&mut self, method: &MethodDefinition<'a>) {
        self.pending = if method.kind == MethodDefinitionKind::Constructor {
            match self.class() {
                Enclosing::Named(name) => Some(name),
                _ => None,
            }
        } else {
            literal_name(&method.key).map(Cow::into_owned)
        };
        if self.pending.is_none() && method.kind == MethodDefinitionKind::Constructor {
            // An unnamed class's constructor is the class's code.
            let class = self.class();
            let value = &method.value;
            self.enter(value.span.start, value.span.end, class, |walker| {
                walk::walk_function(walker, value, ScopeFlags::Constructor);
            });
            return;
        }
        walk::walk_method_definition(self, method);
        self.pending = None;
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        let Some(value) = &property.value else {
            walk::walk_property_definition(self, property);
            return;
        };
        if is_nameable(value) && !property.key.is_computed() {
            self.pending = static_name(&property.key).map(Cow::into_owned);
            walk::walk_property_definition(self, property);
            self.pending = None;
        } else if property.r#static {
            // A static initialiser runs where the class is defined.
            walk::walk_property_definition(self, property);
        } else {
            // An instance initialiser runs on `new`, as the class's code.
            let span = value.span();
            let class = self.class();
            self.enter(span.start, span.end, class, |walker| {
                walk::walk_property_definition(walker, property);
            });
        }
    }

    fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
        if is_nameable(&property.value) && !property.key.is_computed() {
            self.pending = static_name(&property.key).map(Cow::into_owned);
        }
        walk::walk_object_property(self, property);
        self.pending = None;
    }

    fn visit_object_method_property(&mut self, method: &ObjectMethodProperty<'a>) {
        if !method.key.is_computed() {
            self.pending = static_name(&method.key).map(Cow::into_owned);
        }
        walk::walk_object_method_property(self, method);
        self.pending = None;
    }

    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        let name = match &declarator.id {
            BindingPattern::BindingIdentifier(id) => Some(id.name.to_string()),
            _ => None,
        };
        let Some(init) = &declarator.init else {
            walk::walk_variable_declarator(self, declarator);
            return;
        };
        if is_nameable(init) {
            self.pending.clone_from(&name);
        }
        let outer = if self.current == Enclosing::Module {
            std::mem::replace(&mut self.declarator, name)
        } else {
            self.declarator.clone()
        };
        walk::walk_variable_declarator(self, declarator);
        self.declarator = outer;
        self.pending = None;
    }

    fn visit_assignment_expression(&mut self, assignment: &AssignmentExpression<'a>) {
        if is_nameable(&assignment.right) {
            if let AssignmentTarget::StaticMemberExpression(member) = &assignment.left {
                let module_exports = member.property.name == "exports"
                    && matches!(&member.object, Expression::Identifier(id) if id.name == "module");
                if !module_exports {
                    self.pending = Some(member.property.name.to_string());
                }
            }
        }
        walk::walk_assignment_expression(self, assignment);
        self.pending = None;
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.dynamic(call) {
            self.name(call.span.start, FlakeNames::DYNAMIC);
        }
        if let Some(expectation) = expectation_of(self.source, call) {
            self.expects(expectation);
        }
        if self.current == Enclosing::Module && runs_at_load(call) {
            self.at_load
                .insert(call.callee.get_inner_expression().span().start);
            for argument in &call.arguments {
                if let Some(expr) = argument.as_expression() {
                    if !matches!(argument, Argument::SpreadElement(_)) {
                        self.at_load
                            .insert(expr.get_inner_expression().span().start);
                    }
                }
            }
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_identifier_reference(&mut self, id: &IdentifierReference<'a>) {
        self.name(id.span.start, id.name.as_str());
        if let Some(Some(imported)) = self.imports.get(id.name.as_str()) {
            if imported != id.name.as_str() {
                let imported = imported.clone();
                self.name(id.span.start, &imported);
            }
        }
    }

    fn visit_computed_member_expression(&mut self, member: &ComputedMemberExpression<'a>) {
        walk::walk_computed_member_expression(self, member);
        if let Some(key) = literal_key(&member.expression) {
            self.name(member.expression.span().start, &key);
        }
    }

    fn visit_binding_property(&mut self, property: &BindingProperty<'a>) {
        if let Some(key) = literal_name(&property.key) {
            self.name(property.key.span().start, &key);
        }
        walk::walk_binding_property(self, property);
    }

    fn visit_export_default_declaration(&mut self, export: &ExportDefaultDeclaration<'a>) {
        match &export.declaration {
            ExportDefaultDeclarationKind::FunctionDeclaration(func) => match &func.id {
                Some(id) => self.link("default", id.name.as_str()),
                None => self.pending = Some("default".to_owned()),
            },
            ExportDefaultDeclarationKind::ClassDeclaration(class) => match &class.id {
                Some(id) => self.link("default", id.name.as_str()),
                None => self.pending = Some("default".to_owned()),
            },
            ExportDefaultDeclarationKind::Identifier(id) => {
                // Exporting a binding runs nothing: link the name, record no reference.
                self.link("default", id.name.as_str());
                return;
            }
            declaration => {
                if declaration.as_expression().is_some_and(is_nameable) {
                    self.pending = Some("default".to_owned());
                }
            }
        }
        walk::walk_export_default_declaration(self, export);
        self.pending = None;
    }

    fn visit_export_named_declaration(&mut self, export: &ExportNamedDeclaration<'a>) {
        // An export list runs nothing: link renamed names, walk nothing.
        for specifier in &export.specifiers {
            let (local, exported) = (specifier.local.name(), specifier.exported.name());
            if local != exported {
                self.link(&exported, &local);
            }
        }
    }

    fn visit_static_member_expression(&mut self, member: &StaticMemberExpression<'a>) {
        if self.link != Some(member.span) {
            for expectation in Expectation::properties_of(member) {
                self.expects(expectation);
            }
        }
        self.link = Some(member.object.get_inner_expression().span());
        walk::walk_static_member_expression(self, member);
        self.name(member.property.span.start, member.property.name.as_str());
    }
}
