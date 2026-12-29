//! Which callbacks certainly fail when the render under test came up empty, because they use
//! an element that is then missing: the raw material `absence-anchor` reads beside throwing
//! queries and assertions.

use std::cell::LazyCell;
use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    Argument, ArrowFunctionBody, ArrowFunctionExpression, AssignmentExpression,
    AssignmentTargetPropertyIdentifier, AwaitExpression, BindingIdentifier, BindingPattern,
    BlockStatement, CallExpression, ChainElement, ChainExpression, Class, ComputedMemberExpression,
    ConditionalExpression, Declaration, DoWhileStatement, ExportDefaultDeclarationKind, Expression,
    ForInStatement, ForOfStatement, ForStatement, FormalParameters, Function, FunctionBody,
    IdentifierReference, IfStatement, ImportDeclaration, ImportDeclarationSpecifier,
    JSXElementName, LabeledStatement, LogicalExpression, MemberExpression, NewExpression,
    ObjectPropertyKind, PrivateFieldExpression, Program, ReturnStatement, SimpleAssignmentTarget,
    Statement, StaticMemberExpression, SwitchStatement, TryStatement, VariableDeclarator,
    WhileStatement,
};
use oxc_ast_visit::{walk, Visit};
use oxc_span::Span;
use oxc_syntax::scope::ScopeFlags;

use crate::flake::hook_of;
use crate::property_key::literal_name;
use crate::{Module, ThrowingQuery};

/// What one file's code does on an empty render, and the names that lead to other files.
#[derive(Debug, Default)]
pub(crate) struct EmptyRender {
    /// The callbacks of the file's calls, each with the byte range of its call.
    callbacks: Vec<((u32, u32), Ran)>,
    /// The functions of the file whose name means one thing in it.
    functions: HashMap<String, Ran>,
    /// Each import's local name, with its specifier and what it imports from there.
    imports: HashMap<String, (String, Imported)>,
    /// Each exported name, with what it stands for.
    exports: HashMap<String, Exported>,
    /// The specifiers whose every export the file exports too (`export * from`).
    stars: Vec<String>,
    /// Whether any code of the file makes nodes by hand.
    makes_nodes: bool,
    /// The names any code of the file refers to.
    mentions: Vec<String>,
}

/// What an import names in its module.
#[derive(Debug)]
enum Imported {
    Name(String),
    Namespace,
}

/// What an exported name stands for.
#[derive(Debug)]
enum Exported {
    /// A name of the file's own.
    Local(String),
    /// A name of another module (`export { a } from './b'`).
    From(String, String),
}

/// What certainly runs in one function, whenever it returns.
#[derive(Debug, Default)]
struct Ran {
    is_async: bool,
    /// Whether it makes nodes by hand, in any part of it: see [`FileFacts::nodes_made`]. Read,
    /// like `mentions`, for a function with a name only.
    makes_nodes: bool,
    /// The names it refers to, in any part of it.
    mentions: Vec<String>,
    /// Whether it uses an element looked up off the render in a way that throws.
    fails: bool,
    /// Which of its parameters it hands to `fireEvent.*`.
    fires: Vec<(usize, Throw)>,
    /// The Testing Library queries it runs that throw when they find nothing.
    queries: Vec<Throw>,
    /// The functions it calls by name.
    calls: Vec<Called>,
}

/// Where an error goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Throw {
    /// To the caller.
    Now,
    /// Into the promise the function returns, lost unless something awaits it.
    Later,
}

/// One call of a function by its name.
#[derive(Debug)]
struct Called {
    name: String,
    /// Whether the file declares the name, rather than importing it.
    is_own: bool,
    /// The member called, on a namespace import (`touch.startTouch(…)`).
    member: Option<String>,
    /// Whether the promise it returns is awaited, or returned to a caller that awaits it.
    settled: bool,
    /// Where an error thrown at the call goes.
    throw: Throw,
    /// What it is passed, up to the first spread.
    arguments: Vec<Kind>,
}

/// Read one file.
pub(crate) fn collect(program: &Program<'_>) -> EmptyRender {
    let mut file = FileFacts::default();
    file.visit_program(program);
    file.mentioned.sort_unstable();
    let mut functions = Functions {
        file: &file,
        lookups: HashSet::new(),
        ran: HashMap::new(),
    };
    functions.visit_program(program);
    let ran = functions.ran;
    file.lookups = functions.lookups;
    let mut callbacks = Callbacks {
        file: &file,
        ran: Vec::new(),
    };
    callbacks.visit_program(program);
    let mut names = EmptyRender {
        callbacks: callbacks.ran,
        functions: ran,
        makes_nodes: !file.nodes_made.is_empty(),
        mentions: file.mentions(program.span),
        ..EmptyRender::default()
    };
    names.read_modules(program);
    names
}

impl EmptyRender {
    /// Read the file's imports and exports.
    fn read_modules(&mut self, program: &Program<'_>) {
        for statement in &program.body {
            match statement {
                Statement::ImportDeclaration(import) => {
                    let specifier = import.source.value.as_str().unwrap_or_default();
                    for binding in import.specifiers.iter().flatten() {
                        let (local, imported) = match binding {
                            ImportDeclarationSpecifier::ImportSpecifier(s) => {
                                (&s.local, Imported::Name(s.imported.name().to_string()))
                            }
                            ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                                (&s.local, Imported::Name("default".to_owned()))
                            }
                            ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => {
                                (&s.local, Imported::Namespace)
                            }
                        };
                        self.imports
                            .insert(local.name.to_string(), (specifier.to_owned(), imported));
                    }
                }
                Statement::ExportAllDeclaration(export) if export.exported.is_none() => {
                    let specifier = export.source.value.as_str().unwrap_or_default();
                    self.stars.push(specifier.to_owned());
                }
                Statement::ExportDeclaration(export) => self.export_declared(&export.declaration),
                Statement::ExportNamedDeclaration(export) => {
                    for binding in &export.specifiers {
                        self.exports.insert(
                            binding.exported.name().to_string(),
                            Exported::Local(binding.local.name().to_string()),
                        );
                    }
                }
                Statement::ExportFromDeclaration(export) => {
                    let specifier = export.source.value.as_str().unwrap_or_default();
                    for binding in &export.specifiers {
                        self.exports.insert(
                            binding.exported.name().to_string(),
                            Exported::From(specifier.to_owned(), binding.local.name().to_string()),
                        );
                    }
                }
                Statement::ExportDefaultDeclaration(export) => {
                    let name = match &export.declaration {
                        ExportDefaultDeclarationKind::FunctionDeclaration(function) => {
                            function.id.as_ref().map(|id| id.name.to_string())
                        }
                        ExportDefaultDeclarationKind::Identifier(id) => Some(id.name.to_string()),
                        _ => None,
                    };
                    if let Some(name) = name {
                        self.exports
                            .insert("default".to_owned(), Exported::Local(name));
                    }
                }
                _ => {}
            }
        }
    }

    fn export_declared(&mut self, declaration: &Declaration<'_>) {
        let mut export = |name: &str| {
            self.exports
                .insert(name.to_owned(), Exported::Local(name.to_owned()));
        };
        match declaration {
            Declaration::FunctionDeclaration(function) => {
                if let Some(id) = &function.id {
                    export(&id.name);
                }
            }
            Declaration::VariableDeclaration(variables) => {
                for declarator in &variables.declarations {
                    if let BindingPattern::BindingIdentifier(id) = &declarator.id {
                        export(&id.name);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The byte ranges of the calls of each file whose callback fails on an empty render, once
/// every import of `modules` is resolved: `files` holds each file's path and what it does.
pub(crate) fn link(
    modules: &[Module],
    files: &[(String, EmptyRender)],
) -> HashMap<String, Vec<(u32, u32)>> {
    let project = Project {
        files: files
            .iter()
            .map(|(path, file)| (path.as_str(), file))
            .collect(),
        modules: modules.iter().map(|m| (m.path.as_str(), m)).collect(),
    };
    files
        .iter()
        .map(|(path, file)| {
            // Read only for a file that would count an element: it follows calls far.
            let nodes_made = LazyCell::new(|| project.reaches_a_maker(path, file));
            let failing = file
                .callbacks
                .iter()
                .filter(|(_, ran)| {
                    project.misses_an_element(path, ran) && !*nodes_made
                        || project.misses_a_query(path, ran)
                })
                .map(|(range, _)| *range)
                .collect();
            (path.clone(), failing)
        })
        .collect()
}

/// Every file, by path.
struct Project<'m> {
    files: HashMap<&'m str, &'m EmptyRender>,
    modules: HashMap<&'m str, &'m Module>,
}

/// A function: its file and its name there.
type Place<'m> = (&'m str, &'m str);

impl<'m> Project<'m> {
    /// Whether the file at `path` refers to a function that makes nodes by hand, itself or
    /// through the functions it refers to in turn: a lookup in the file may then find one. What
    /// an import names that is no function read here counts by its whole file.
    fn reaches_a_maker(&self, path: &'m str, file: &'m EmptyRender) -> bool {
        let mut seen = HashSet::new();
        let mut next: Vec<Place<'m>> = file.mentions.iter().map(|name| (path, &**name)).collect();
        while let Some((path, name)) = next.pop() {
            if !seen.insert((path, name)) {
                continue;
            }
            let import = self.files.get(path).and_then(|file| file.imports.get(name));
            let place = match import {
                None => (path, name),
                Some((specifier, imported)) => {
                    let Some(module) = self.resolved(path, specifier) else {
                        continue;
                    };
                    let place = match imported {
                        Imported::Name(name) => self.exported(module, name, &mut HashSet::new()),
                        Imported::Namespace => None,
                    };
                    place.unwrap_or((module, ""))
                }
            };
            if let Some(ran) = self.ran(place) {
                if ran.makes_nodes {
                    return true;
                }
                next.extend(ran.mentions.iter().map(|name| (place.0, &**name)));
            } else if import.is_some() && self.files.get(place.0).is_some_and(|f| f.makes_nodes) {
                return true;
            }
        }
        false
    }

    /// Whether a callback of the file at `path` uses an element looked up off the render in a
    /// way that throws, itself or through a helper that fires at it.
    fn misses_an_element(&self, path: &'m str, ran: &'m Ran) -> bool {
        ran.fails
            || ran.calls.iter().any(|call| {
                let given = call.arguments.iter().enumerate();
                given
                    .filter(|(_, given)| **given == Kind::Element)
                    .any(|(index, _)| self.fires(path, call, index, &mut HashSet::new()).is_some())
            })
    }

    /// Whether a callback of the file at `path` runs a throwing query in a helper it reaches
    /// through a module that re-exports it.
    fn misses_a_query(&self, path: &'m str, ran: &'m Ran) -> bool {
        ran.calls.iter().any(|call| {
            self.queries_beyond(path, call, &mut HashSet::new())
                .is_some()
        })
    }

    /// Where the error of a throwing query goes when `call`, in the file at `path`, reaches a
    /// function that runs one through a module that re-exports it, directly or through a
    /// function of the calling file. A helper imported straight from its own module is left to
    /// `absence-anchor`, which reads those by name.
    fn queries_beyond(
        &self,
        path: &'m str,
        call: &'m Called,
        seen: &mut HashSet<Place<'m>>,
    ) -> Option<Throw> {
        let place = self.callee(path, call)?;
        if !seen.insert(place) {
            return None;
        }
        if !call.is_own {
            let (specifier, _) = self.files.get(path)?.imports.get(&call.name)?;
            return if self.resolved(path, specifier) == Some(place.0) {
                None
            } else {
                call.pass_on(self.queries(place, seen)?)
            };
        }
        let ran = self.ran(place)?;
        let throw = ran
            .calls
            .iter()
            .filter_map(|inner| self.queries_beyond(path, inner, seen))
            .min()?;
        call.pass_on(ran.throw(throw))
    }

    /// Where the error of a throwing query goes that a function runs, itself or through another
    /// function of its file.
    fn queries(&self, place: Place<'m>, seen: &mut HashSet<Place<'m>>) -> Option<Throw> {
        let ran = self.ran(place)?;
        let calls = ran.calls.iter().filter(|call| call.is_own);
        let throw = calls
            .filter_map(|call| {
                let inner = self.callee(place.0, call)?;
                let thrown = seen.insert(inner).then(|| self.queries(inner, seen))??;
                call.pass_on(thrown)
            })
            .chain(ran.queries.iter().copied())
            .min()?;
        Some(ran.throw(throw))
    }

    fn ran(&self, (path, name): Place<'m>) -> Option<&'m Ran> {
        self.files.get(path)?.functions.get(name)
    }

    /// Where the error of a missing element goes when `call`, in the file at `path`, passes it
    /// at `index` to a function that hands it to `fireEvent.*`. `None` when it hands it to
    /// none, or the error is lost.
    fn fires(
        &self,
        path: &'m str,
        call: &'m Called,
        index: usize,
        seen: &mut HashSet<(Place<'m>, usize)>,
    ) -> Option<Throw> {
        let place = self.callee(path, call)?;
        if !seen.insert((place, index)) {
            return None;
        }
        let ran = self.ran(place)?;
        let own = ran
            .fires
            .iter()
            .filter(|(fired, _)| *fired == index)
            .map(|(_, throw)| *throw);
        let handed = ran.calls.iter().flat_map(|inner| {
            inner
                .arguments
                .iter()
                .enumerate()
                .filter(|(_, given)| **given == Kind::Parameter(index))
                .map(move |(at, _)| (inner, at))
        });
        let throw = own
            .chain(handed.filter_map(|(inner, at)| self.fires(place.0, inner, at, seen)))
            .min()?;
        call.pass_on(ran.throw(throw))
    }

    /// The function a call reaches.
    fn callee(&self, path: &'m str, call: &'m Called) -> Option<Place<'m>> {
        let file = self.files.get(path)?;
        if call.is_own {
            let (name, _) = file.functions.get_key_value(&call.name)?;
            return Some((path, name));
        }
        let (specifier, imported) = file.imports.get(&call.name)?;
        let name = match (imported, &call.member) {
            (Imported::Name(name), None) => name,
            (Imported::Namespace, Some(member)) => member,
            _ => return None,
        };
        self.exported(self.resolved(path, specifier)?, name, &mut HashSet::new())
    }

    /// The file a specifier of the file at `path` resolved to.
    fn resolved(&self, path: &str, specifier: &str) -> Option<&'m str> {
        let module = self.modules.get(path)?;
        let import = module.imports.iter().find(|i| i.specifier == specifier)?;
        import.resolved.as_deref()
    }

    /// The function that the file at `path` exports as `name`, followed through the modules it
    /// re-exports from.
    fn exported(
        &self,
        path: &'m str,
        name: &'m str,
        seen: &mut HashSet<Place<'m>>,
    ) -> Option<Place<'m>> {
        if !seen.insert((path, name)) {
            return None;
        }
        let file = self.files.get(path)?;
        match file.exports.get(name) {
            Some(Exported::Local(local)) => match file.imports.get(local) {
                Some((specifier, Imported::Name(name))) => {
                    self.exported(self.resolved(path, specifier)?, name, seen)
                }
                Some((_, Imported::Namespace)) => None,
                None => Some((path, local)),
            },
            Some(Exported::From(specifier, name)) => {
                self.exported(self.resolved(path, specifier)?, name, seen)
            }
            // `export *` leaves the default export out.
            None if name == "default" => None,
            None => file
                .stars
                .iter()
                .find_map(|specifier| self.exported(self.resolved(path, specifier)?, name, seen)),
        }
    }
}

impl Ran {
    /// Where an error thrown in the function goes: into its promise when it is async.
    const fn throw(&self, thrown: Throw) -> Throw {
        if self.is_async {
            Throw::Later
        } else {
            thrown
        }
    }
}

impl Called {
    /// Where an error the callee throws goes from here.
    fn pass_on(&self, thrown: Throw) -> Option<Throw> {
        match thrown {
            Throw::Now => Some(self.throw),
            Throw::Later => self.settled.then_some(Throw::Later),
        }
    }
}

/// What an expression is to the render, on an empty one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An element looked up off the render: `null` or `undefined`.
    Element,
    /// A list of such elements: empty.
    List,
    /// The document, where the render is attached beside other nodes.
    Document,
    /// The render's `container`, there whatever the component rendered.
    Container,
    /// What a `render*` call returns, or `screen`.
    Queries,
    /// A `queryBy*` taken off one.
    Query,
    /// A `queryAllBy*` taken off one.
    QueryAll,
    /// The parameter of the function being read at this position.
    Parameter(usize),
    /// Anything else.
    Other,
}

/// What a file says about its names and its nodes, read before its callbacks.
#[derive(Default)]
struct FileFacts {
    /// The names it declares itself, every binding but an import, each with how many times.
    own: HashMap<String, u32>,
    /// The names it imports.
    imported: HashSet<String>,
    /// The names it assigns after declaring them, each with where.
    assigned: HashMap<String, Vec<u32>>,
    /// Where it makes nodes by hand (`document.createElement`, `innerHTML = '<p>'`). A lookup
    /// may then find one of those, whatever the component rendered.
    nodes_made: Vec<u32>,
    /// Each name it refers to, other than as a JSX element, after where: a component's nodes
    /// are the render's.
    mentioned: Vec<(u32, String)>,
    /// Whether its library's `fireEvent` and `act` are async, as Vue's and Svelte's are.
    has_async_events: bool,
    /// Its functions that do nothing but look up an element off the render and return it.
    lookups: HashSet<String>,
}

fn within(code: Span, at: u32) -> bool {
    (code.start..code.end).contains(&at)
}

impl FileFacts {
    fn assign(&mut self, id: &IdentifierReference<'_>) {
        self.assigned
            .entry(id.name.to_string())
            .or_default()
            .push(id.span.start);
    }

    /// Whether `name` is a global or an import here, so means what the library calls it.
    fn is_foreign(&self, name: &str) -> bool {
        !self.own.contains_key(name)
    }

    /// Whether `name` is assigned within `code`, where every assignment of a name it binds is.
    fn assigns(&self, name: &str, code: Span) -> bool {
        self.assigned
            .get(name)
            .is_some_and(|places| places.iter().any(|at| within(code, *at)))
    }

    /// Whether `name` is declared once here, imported nowhere and never assigned, so that it
    /// means one thing wherever it is used.
    fn is_single(&self, name: &str) -> bool {
        self.own.get(name) == Some(&1)
            && !self.imported.contains(name)
            && !self.assigned.contains_key(name)
    }

    /// The names `code` refers to, each once.
    fn mentions(&self, code: Span) -> Vec<String> {
        let from = self.mentioned.partition_point(|(at, _)| *at < code.start);
        let names: HashSet<&String> = self.mentioned[from..]
            .iter()
            .take_while(|(at, _)| *at < code.end)
            .map(|(_, name)| name)
            .collect();
        names.into_iter().cloned().collect()
    }
}

impl<'a> Visit<'a> for FileFacts {
    fn visit_import_declaration(&mut self, import: &ImportDeclaration<'a>) {
        let specifier = import.source.value.as_str().unwrap_or_default();
        // The file may take the library from a module of the project, but not its components.
        self.has_async_events |= [".vue", ".svelte"]
            .iter()
            .any(|end| specifier.ends_with(end))
            || ["@testing-library/vue", "@testing-library/svelte"]
                .iter()
                .any(|library| specifier.starts_with(library));
        for binding in import.specifiers.iter().flatten() {
            self.imported.insert(binding.local().name.to_string());
        }
    }

    fn visit_binding_identifier(&mut self, id: &BindingIdentifier<'a>) {
        *self.own.entry(id.name.to_string()).or_default() += 1;
    }

    fn visit_identifier_reference(&mut self, id: &IdentifierReference<'a>) {
        self.mentioned.push((id.span.start, id.name.to_string()));
    }

    fn visit_jsx_element_name(&mut self, _name: &JSXElementName<'a>) {}

    fn visit_new_expression(&mut self, new: &NewExpression<'a>) {
        if matches!(&new.callee, Expression::Identifier(id)
            if matches!(id.name.as_str(), "Image" | "Option" | "Audio") && self.is_foreign(&id.name))
        {
            self.nodes_made.push(new.span.start);
        }
        walk::walk_new_expression(self, new);
    }

    fn visit_static_member_expression(&mut self, member: &StaticMemberExpression<'a>) {
        // A class or an attribute set on `<html>` or `<body>` is one a lookup may find.
        let marks = matches!(
            member.property.name.as_str(),
            "classList" | "className" | "dataset" | "setAttribute" | "toggleAttribute"
        );
        if marks && is_document_root(&member.object) {
            self.nodes_made.push(member.span.start);
        }
        walk::walk_static_member_expression(self, member);
    }

    fn visit_simple_assignment_target(&mut self, target: &SimpleAssignmentTarget<'a>) {
        if let SimpleAssignmentTarget::AssignmentTargetIdentifier(id) = target {
            self.assign(id);
        }
        walk::walk_simple_assignment_target(self, target);
    }

    fn visit_assignment_target_property_identifier(
        &mut self,
        property: &AssignmentTargetPropertyIdentifier<'a>,
    ) {
        self.assign(&property.binding);
        walk::walk_assignment_target_property_identifier(self, property);
    }

    fn visit_assignment_expression(&mut self, assignment: &AssignmentExpression<'a>) {
        let written = assignment.left.as_member_expression();
        let sets_markup = written
            .and_then(MemberExpression::static_property_name)
            .is_some_and(|name| matches!(name.as_str(), Some("innerHTML" | "outerHTML")));
        let empties =
            matches!(&assignment.right, Expression::StringLiteral(text) if text.value.is_empty());
        if sets_markup && !empties {
            self.nodes_made.push(assignment.span.start);
        }
        walk::walk_assignment_expression(self, assignment);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if let Expression::StaticMemberExpression(member) = call.callee.get_inner_expression() {
            let makes_nodes = match member.property.name.as_str() {
                // React and Preact have a `createElement` of their own, which makes no node.
                "createElement" | "createElementNS" | "write" | "writeln" => {
                    is_document(&member.object)
                }
                "importNode"
                | "insertAdjacentHTML"
                | "createContextualFragment"
                | "parseFromString"
                | "cloneNode" => true,
                _ => false,
            };
            if makes_nodes {
                self.nodes_made.push(call.span.start);
            }
        }
        walk::walk_call_expression(self, call);
    }
}

/// Whether an expression is a document: `document`, `window.document`, `node.ownerDocument`.
fn is_document(expression: &Expression<'_>) -> bool {
    matches!(called_name(expression), Some("document" | "ownerDocument"))
}

/// Whether an expression is a document's `<html>` or `<body>`.
fn is_document_root(expression: &Expression<'_>) -> bool {
    matches!(expression.get_inner_expression(), Expression::StaticMemberExpression(member)
        if matches!(member.property.name.as_str(), "body" | "documentElement")
            && is_document(&member.object))
}

/// Whether a CSS selector can match only a node some component or test made: not a node every
/// document has, and not the bare `div` a testing library wraps the render in. A selector that
/// is no literal cannot be told, nor can one whose tag is computed. On the document an id is
/// left out as well: a page or a setup file gives its own nodes one, for a render to go in.
fn names_a_rendered_node(selector: Option<&Argument<'_>>, root: Kind) -> bool {
    let text = match selector.and_then(Argument::as_expression) {
        Some(Expression::StringLiteral(literal)) => {
            literal.value.as_str().unwrap_or_default().to_owned()
        }
        Some(Expression::TemplateLiteral(template)) => {
            let parts: Vec<&str> = template
                .quasis
                .iter()
                .map(|quasi| quasi.value.raw.as_str())
                .collect();
            parts.join(COMPUTED)
        }
        _ => return false,
    };
    let bare = without_brackets(&text);
    !(bare.is_empty() || root == Kind::Document && bare.contains('#'))
        && bare.split(',').all(|part| {
            let last = part
                .split([' ', '\n', '\t', '>', '+', '~'])
                .rfind(|compound| !compound.is_empty())
                .unwrap_or_default();
            let (tag, rest) = last.split_at(last.find(['.', '#', '[', ':']).unwrap_or(last.len()));
            let tag = tag.to_ascii_lowercase();
            let qualified = rest.contains(['.', '#', '[']);
            !tag.contains(COMPUTED)
                && !DOCUMENT_TAGS.contains(&tag.as_str())
                && (qualified || !matches!(tag.as_str(), "" | "*" | "div"))
        })
}

/// Stands for a `${…}` in a selector. No selector holds it.
const COMPUTED: &str = "\0";

/// The tags of the nodes a document has, or keeps in its head, before any render.
const DOCUMENT_TAGS: &[&str] = &[
    "base", "body", "head", "html", "link", "meta", "script", "style", "title",
];

/// A selector with what its brackets and parentheses hold left out, so that a comma or a space
/// in there separates nothing.
fn without_brackets(selector: &str) -> String {
    let mut depth = 0_u32;
    selector
        .chars()
        .filter(|c| match c {
            '[' | '(' => {
                depth += 1;
                depth == 1
            }
            ']' | ')' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect()
}

/// A function's code, however it is written.
#[derive(Clone, Copy)]
enum Code<'e, 'a> {
    Arrow(&'e ArrowFunctionExpression<'a>),
    Function(&'e Function<'a>),
}

impl<'e, 'a> Code<'e, 'a> {
    fn of_argument(argument: &'e Argument<'a>) -> Option<Self> {
        argument.as_expression().and_then(Self::of)
    }

    fn of(expression: &'e Expression<'a>) -> Option<Self> {
        match expression {
            Expression::ArrowFunctionExpression(arrow) => Some(Self::Arrow(arrow)),
            Expression::FunctionExpression(function) => Some(Self::Function(function)),
            _ => None,
        }
    }

    const fn span(self) -> Span {
        match self {
            Self::Arrow(arrow) => arrow.span,
            Self::Function(function) => function.span,
        }
    }

    /// Whether calling it runs none of it.
    const fn is_generator(self) -> bool {
        matches!(self, Self::Function(function) if function.generator)
    }

    const fn is_async(self) -> bool {
        match self {
            Self::Arrow(arrow) => arrow.r#async,
            Self::Function(function) => function.r#async,
        }
    }

    fn parameters(self) -> &'e FormalParameters<'a> {
        match self {
            Self::Arrow(arrow) => &arrow.params,
            Self::Function(function) => &function.params,
        }
    }

    /// Its statements; none for an arrow function that is one expression.
    fn body(self) -> Option<&'e FunctionBody<'a>> {
        match self {
            Self::Arrow(arrow) => match &arrow.body {
                ArrowFunctionBody::FunctionBody(body) => Some(body),
                _ => None,
            },
            Self::Function(function) => function.body.as_deref(),
        }
    }

    /// The expression an arrow function is.
    fn expression(self) -> Option<&'e Expression<'a>> {
        match self {
            Self::Arrow(arrow) => arrow.body.as_expression(),
            Self::Function(_) => None,
        }
    }

    /// What it returns, when returning it is all it does.
    fn only_return(self) -> Option<&'e Expression<'a>> {
        let returned = self
            .body()
            .and_then(|body| match body.statements.as_slice() {
                [Statement::ReturnStatement(statement)] => statement.argument.as_ref(),
                _ => None,
            });
        returned.or_else(|| self.expression())
    }
}

/// Visits every function of a file that has a name of its own.
struct Functions<'f> {
    file: &'f FileFacts,
    lookups: HashSet<String>,
    ran: HashMap<String, Ran>,
}

impl Functions<'_> {
    fn read(&mut self, name: &str, code: Code<'_, '_>) {
        if !self.file.is_single(name) || code.is_generator() {
            return;
        }
        if Body::new(self.file, code).returns_element(code) {
            self.lookups.insert(name.to_owned());
        }
        let mut ran = Body::new(self.file, code).read(code);
        let mut made = self.file.nodes_made.iter();
        ran.makes_nodes = made.any(|at| within(code.span(), *at));
        ran.mentions = self.file.mentions(code.span());
        self.ran.insert(name.to_owned(), ran);
    }
}

impl<'a> Visit<'a> for Functions<'_> {
    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        if let Some(id) = &function.id {
            self.read(&id.name, Code::Function(function));
        }
        walk::walk_function(self, function, flags);
    }

    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        if let (BindingPattern::BindingIdentifier(id), Some(code)) =
            (&declarator.id, declarator.init.as_ref().and_then(Code::of))
        {
            self.read(&id.name, code);
        }
        walk::walk_variable_declarator(self, declarator);
    }
}

/// Visits every call of a file, reading the callback it is passed.
struct Callbacks<'f> {
    file: &'f FileFacts,
    ran: Vec<((u32, u32), Ran)>,
}

impl<'a> Visit<'a> for Callbacks<'_> {
    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        let callback = call.arguments.iter().rev().find_map(Code::of_argument);
        // What `act` and `waitFor` run is read with the callback that calls them.
        let is_inner = matches!(called_name(&call.callee), Some("act" | "waitFor"));
        if let Some(callback) = callback.filter(|_| !is_inner) {
            let mut body = Body::new(self.file, callback);
            // A hook may run before the render, or after it is gone.
            if hook_of(&call.callee).is_some() {
                body.document = Kind::Other;
            }
            let ran = body.read(callback);
            if ran.fails || !ran.calls.is_empty() {
                self.ran.push(((call.span.start, call.span.end), ran));
            }
        }
        walk::walk_call_expression(self, call);
    }
}

/// Reads the part of one callback's body that runs whenever the callback returns: no branch, no
/// loop body, no `try` whose errors are caught, no nested function, and nothing after a place
/// where the callback may have ended early.
struct Body<'f> {
    file: &'f FileFacts,
    /// The range of the function being read.
    code: Span,
    /// What each name bound so far is, by scope, the innermost last.
    scopes: Vec<HashMap<String, Kind>>,
    /// The call whose promise the code being read awaits, or returns to a caller that does.
    settled: Option<Span>,
    /// Whether the promise the function being read returns is awaited.
    returns: bool,
    /// Whether the callback may have ended before the code being read.
    ended: bool,
    /// What `document` is: nothing to look an element up on before the render.
    document: Kind,
    /// Where an error thrown here goes: into a promise inside an async callback of `act`.
    throw: Throw,
    /// Whether this is a callback of `waitFor`, where only a query or a helper's query counts.
    polled: bool,
    /// What was read.
    ran: Ran,
}

impl<'f> Body<'f> {
    fn new(file: &'f FileFacts, code: Code<'_, '_>) -> Self {
        Self {
            file,
            code: code.span(),
            scopes: Vec::new(),
            settled: None,
            returns: true,
            ended: false,
            document: Kind::Document,
            throw: Throw::Now,
            polled: false,
            ran: Ran::default(),
        }
    }

    /// What certainly runs in `code`.
    fn read(mut self, code: Code<'_, '_>) -> Ran {
        self.ran.is_async = code.is_async();
        self.run(code);
        self.ran
    }

    /// Read a function as code that runs here.
    fn run(&mut self, code: Code<'_, '_>) {
        self.scopes.push(HashMap::new());
        self.bind_parameters(code.parameters());
        if let Some(body) = code.body() {
            self.visit_function_body(body);
        } else if let Some(expression) = code.expression() {
            self.visit_returned(expression);
        }
        self.scopes.pop();
    }

    /// Whether all a function does is look up an element off the render and return it.
    fn returns_element(&mut self, code: Code<'_, '_>) -> bool {
        self.scopes.push(HashMap::new());
        self.bind_parameters(code.parameters());
        !code.is_async()
            && code
                .only_return()
                .is_some_and(|returned| self.kind(returned) == Kind::Element)
    }

    /// Read what `waitFor` runs, over and over until it stops throwing: a query that never
    /// finds its element fails the promise `waitFor` returns.
    fn run_polled(&mut self, wait: &CallExpression<'_>, settled: bool) {
        let polled = std::mem::replace(&mut self.polled, true);
        let throw = std::mem::replace(&mut self.throw, Throw::Later);
        if settled {
            self.run_act(wait, settled);
        }
        self.throw = throw;
        self.polled = polled;
    }

    /// Read what `act` runs. It throws what its callback throws; an async callback, or an async
    /// `act`, throws into the promise `act` returns, lost unless something awaits it.
    fn run_act(&mut self, act: &CallExpression<'_>, settled: bool) {
        let Some(callback) = act.arguments.first().and_then(Code::of_argument) else {
            return;
        };
        let is_async = callback.is_async() || self.file.has_async_events;
        // A `return` ends the callback alone, a skip the whole test.
        let mut exits = Exits::default();
        if let Some(body) = callback.body() {
            exits.visit_function_body(body);
        }
        if is_async && !settled {
            self.ended |= exits.skips;
            return;
        }
        let returns = std::mem::replace(&mut self.returns, settled);
        let throw = self.throw;
        if is_async {
            self.throw = Throw::Later;
        }
        let ended = self.ended;
        self.run(callback);
        self.ended = ended || exits.skips;
        self.throw = throw;
        self.returns = returns;
    }

    fn visit_returned(&mut self, expression: &Expression<'_>) {
        if self.returns {
            self.settle(expression);
        }
        self.visit_expression(expression);
    }

    /// Note that the promise of `expression` is awaited, when it is a call.
    fn settle(&mut self, expression: &Expression<'_>) {
        if let Expression::CallExpression(call) = expression.get_inner_expression() {
            self.settled = Some(call.span);
        }
    }

    fn bind(&mut self, name: &str, kind: Kind) {
        let kind = if self.file.assigns(name, self.code) {
            Kind::Other
        } else {
            kind
        };
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), kind);
        }
    }

    /// Bind every name of a pattern the reader does not follow, so that it hides an outer one.
    fn bind_others(&mut self, pattern: &BindingPattern<'_>) {
        for id in pattern.get_binding_identifiers() {
            self.bind(id.name.as_str(), Kind::Other);
        }
    }

    fn bind_parameters(&mut self, parameters: &FormalParameters<'_>) {
        for (index, parameter) in parameters.items.iter().enumerate() {
            self.bind_others(&parameter.pattern);
            // A default would take the place of an `undefined`.
            if let (BindingPattern::BindingIdentifier(id), None) =
                (&parameter.pattern, &parameter.initializer)
            {
                self.bind(&id.name, Kind::Parameter(index));
            }
        }
        if let Some(rest) = &parameters.rest {
            self.bind_others(&rest.rest.argument);
        }
    }

    fn bound(&self, name: &str) -> Option<Kind> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }

    /// Pass over a statement that may not run, noting whether it can end the callback.
    fn pass(&mut self, statement: &Statement<'_>) {
        self.ended |= Exits::found_in(|exits| exits.visit_statement(statement));
    }

    /// Record that a member of `object` is read, which throws on a missing element.
    fn read_member(&mut self, object: &Expression<'_>) {
        if !self.polled && self.kind(object) == Kind::Element {
            self.ran.fails = true;
        }
    }

    fn kind(&self, expression: &Expression<'_>) -> Kind {
        match expression.get_inner_expression() {
            Expression::CallExpression(call) => self.call_kind(call),
            Expression::ComputedMemberExpression(member)
                if matches!(member.expression, Expression::NumericLiteral(_)) =>
            {
                let list = match member.object.get_inner_expression() {
                    Expression::Identifier(id) => self.name_kind(&id.name),
                    Expression::CallExpression(call) => self.call_kind(call),
                    _ => Kind::Other,
                };
                if list == Kind::List {
                    Kind::Element
                } else {
                    Kind::Other
                }
            }
            _ => self.root_kind(expression),
        }
    }

    fn name_kind(&self, name: &str) -> Kind {
        match self.bound(name) {
            Some(kind) => kind,
            None if !self.file.is_foreign(name) => Kind::Other,
            None if name == "screen" => Kind::Queries,
            None if name == "document" => self.document,
            None => Kind::Other,
        }
    }

    /// What a lookup is made on: a name, a render call, or the `container` of either. A longer
    /// chain is followed no further, so that reading one takes a time linear in its length.
    fn root_kind(&self, expression: &Expression<'_>) -> Kind {
        let source = |expression: &Expression<'_>| match expression.get_inner_expression() {
            Expression::Identifier(id) => self.name_kind(&id.name),
            Expression::CallExpression(call) => render_kind(call),
            _ => Kind::Other,
        };
        match expression.get_inner_expression() {
            Expression::StaticMemberExpression(member)
                if member.property.name == "container"
                    && source(&member.object) == Kind::Queries =>
            {
                Kind::Container
            }
            _ => source(expression),
        }
    }

    fn call_kind(&self, call: &CallExpression<'_>) -> Kind {
        if !self.file.nodes_made.is_empty() {
            return Kind::Other;
        }
        match call.callee.get_inner_expression() {
            Expression::Identifier(id) if self.file.lookups.contains(id.name.as_str()) => {
                if self.document == Kind::Document {
                    Kind::Element
                } else {
                    Kind::Other
                }
            }
            Expression::Identifier(id) => match self.bound(&id.name) {
                Some(Kind::Query) => Kind::Element,
                Some(Kind::QueryAll) => Kind::List,
                _ => render_kind(call),
            },
            Expression::StaticMemberExpression(member) => {
                let object = self.root_kind(&member.object);
                let rendered = || names_a_rendered_node(call.arguments.first(), object);
                match (object, member.property.name.as_str()) {
                    (Kind::Container | Kind::Document, "querySelector") if rendered() => {
                        Kind::Element
                    }
                    (
                        Kind::Container | Kind::Document,
                        "querySelectorAll" | "getElementsByTagName",
                    ) if rendered() => Kind::List,
                    (Kind::Container | Kind::Document, "getElementsByClassName") => Kind::List,
                    (Kind::Queries, name) => match query_kind(name) {
                        Kind::Query => Kind::Element,
                        Kind::QueryAll => Kind::List,
                        _ => Kind::Other,
                    },
                    _ => Kind::Other,
                }
            }
            _ => Kind::Other,
        }
    }

    /// Record a call of a function by its name, or of a member of a namespace import.
    fn record_call(&mut self, call: &CallExpression<'_>, settled: bool) {
        let (name, member) = match call.callee.get_inner_expression() {
            Expression::Identifier(id) => (&id.name, None),
            Expression::StaticMemberExpression(member) => match &member.object {
                Expression::Identifier(id) if self.file.is_foreign(&id.name) => {
                    (&id.name, Some(member.property.name.to_string()))
                }
                _ => return,
            },
            _ => return,
        };
        let is_own = !self.file.is_foreign(name);
        if !is_own && !self.file.imported.contains(name.as_str()) {
            return;
        }
        let arguments = call
            .arguments
            .iter()
            .filter(|_| !self.polled)
            .map_while(Argument::as_expression)
            .map(|argument| self.kind(argument))
            .collect();
        self.ran.calls.push(Called {
            name: name.to_string(),
            is_own,
            member,
            settled,
            throw: self.throw,
            arguments,
        });
    }
}

/// Whether a call is of a `render*` function.
fn is_render(call: &CallExpression<'_>) -> bool {
    matches!(call.callee.get_inner_expression(),
        Expression::Identifier(id) if id.name.starts_with("render"))
}

/// What a call of a `render*` function returns.
fn render_kind(call: &CallExpression<'_>) -> Kind {
    let mut arguments = call.arguments.iter().enumerate();
    if is_render(call) && !arguments.any(|(index, given)| sets_container(index, given)) {
        Kind::Queries
    } else {
        Kind::Other
    }
}

/// Whether the argument of a render call at `index` may put the render in a node of the test's
/// own, which may hold more than the render, or over markup that is there already. Options that
/// are not written out whole may.
fn sets_container(index: usize, argument: &Argument<'_>) -> bool {
    match argument
        .as_expression()
        .map(Expression::get_inner_expression)
    {
        Some(Expression::ObjectExpression(options)) => {
            options.properties.iter().any(|property| match property {
                ObjectPropertyKind::ObjectProperty(property) => {
                    matches!(
                        literal_name(&property.key).as_deref(),
                        Some("container" | "baseElement" | "hydrate")
                    )
                }
                ObjectPropertyKind::MethodProperty(_) => false,
                ObjectPropertyKind::SpreadProperty(_) => index > 0,
            })
        }
        Some(Expression::Identifier(_)) => index > 0,
        _ => false,
    }
}

/// The part of an optional chain that always runs: what stands before the first `?.` that can
/// cut it short.
fn before_optional<'e, 'a>(chain: &'e ChainExpression<'a>) -> Option<&'e Expression<'a>> {
    let mut link = match &chain.expression {
        ChainElement::CallExpression(call) => Link::Call(call),
        ChainElement::TSNonNullExpression(assertion) => Link::of(&assertion.expression)?,
        ChainElement::StaticMemberExpression(member) => Link::Static(member),
        ChainElement::ComputedMemberExpression(member) => Link::Computed(member),
        ChainElement::PrivateFieldExpression(member) => Link::Private(member),
    };
    let mut before = None;
    loop {
        let (object, optional) = match link {
            Link::Call(call) => (&call.callee, call.optional),
            Link::Static(member) => (&member.object, member.optional),
            Link::Computed(member) => (&member.object, member.optional),
            Link::Private(member) => (&member.object, member.optional),
        };
        if optional {
            before = Some(object);
        }
        match Link::of(object) {
            Some(inner) => link = inner,
            None => return before,
        }
    }
}

/// One link of a chain of members and calls.
enum Link<'e, 'a> {
    Call(&'e CallExpression<'a>),
    Static(&'e StaticMemberExpression<'a>),
    Computed(&'e ComputedMemberExpression<'a>),
    Private(&'e PrivateFieldExpression<'a>),
}

impl<'e, 'a> Link<'e, 'a> {
    fn of(expression: &'e Expression<'a>) -> Option<Self> {
        match expression {
            Expression::CallExpression(call) => Some(Self::Call(call)),
            Expression::StaticMemberExpression(member) => Some(Self::Static(member)),
            Expression::ComputedMemberExpression(member) => Some(Self::Computed(member)),
            Expression::PrivateFieldExpression(member) => Some(Self::Private(member)),
            Expression::TSNonNullExpression(assertion) => Self::of(&assertion.expression),
            _ => None,
        }
    }
}

/// Looks for a way out of a callback in code that may not run: a `return`, or a call that skips
/// the test (`ctx.skip()`), which ends it as passed. A nested function's own are not.
#[derive(Default)]
struct Exits {
    found: bool,
    /// Whether one of them skips the test.
    skips: bool,
}

impl Exits {
    fn found_in(visit: impl FnOnce(&mut Self)) -> bool {
        let mut exits = Self::default();
        visit(&mut exits);
        exits.found
    }
}

impl<'a> Visit<'a> for Exits {
    fn visit_return_statement(&mut self, _statement: &ReturnStatement<'a>) {
        self.found = true;
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        self.skips |= is_skip(call);
        self.found |= self.skips;
        walk::walk_call_expression(self, call);
    }

    fn visit_function(&mut self, _function: &Function<'a>, _flags: ScopeFlags) {}

    fn visit_arrow_function_expression(&mut self, _arrow: &ArrowFunctionExpression<'a>) {}

    fn visit_class(&mut self, _class: &Class<'a>) {}
}

/// Whether a call skips the running test: `ctx.skip()`, `skip()`, Jasmine's `pending()`.
fn is_skip(call: &CallExpression<'_>) -> bool {
    match call.callee.get_inner_expression() {
        Expression::Identifier(id) => id.name == "skip" || id.name == "pending",
        Expression::StaticMemberExpression(member) => member.property.name == "skip",
        _ => false,
    }
}

/// Which of Testing Library's queries that do not throw a name is.
fn query_kind(name: &str) -> Kind {
    if name.starts_with("queryAllBy") {
        Kind::QueryAll
    } else if name.starts_with("queryBy") {
        Kind::Query
    } else {
        Kind::Other
    }
}

/// The name a callee ends in: `act` of `act` and of `React.act`.
fn called_name<'e>(callee: &'e Expression<'_>) -> Option<&'e str> {
    match callee.get_inner_expression() {
        Expression::Identifier(id) => Some(id.name.as_str()),
        Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
        _ => None,
    }
}

/// Whether a callee is a `fireEvent` method: `fireEvent.click`, `fireEvent['click']`.
fn is_fire_event(callee: &Expression<'_>) -> bool {
    let object = match callee.get_inner_expression() {
        Expression::StaticMemberExpression(member) => &member.object,
        Expression::ComputedMemberExpression(member) => &member.object,
        _ => return false,
    };
    matches!(object.get_inner_expression(), Expression::Identifier(id) if id.name == "fireEvent")
}

impl<'a> Visit<'a> for Body<'_> {
    fn visit_statement(&mut self, statement: &Statement<'a>) {
        if !self.ended {
            walk::walk_statement(self, statement);
        }
    }

    fn visit_return_statement(&mut self, statement: &ReturnStatement<'a>) {
        if let Some(argument) = &statement.argument {
            self.visit_returned(argument);
        }
        self.ended = true;
    }

    fn visit_block_statement(&mut self, block: &BlockStatement<'a>) {
        self.scopes.push(HashMap::new());
        walk::walk_block_statement(self, block);
        self.scopes.pop();
    }

    fn visit_await_expression(&mut self, expression: &AwaitExpression<'a>) {
        self.settle(&expression.argument);
        walk::walk_await_expression(self, expression);
    }

    fn visit_if_statement(&mut self, statement: &IfStatement<'a>) {
        self.visit_expression(&statement.test);
        self.pass(&statement.consequent);
        if let Some(alternate) = &statement.alternate {
            self.pass(alternate);
        }
    }

    fn visit_for_statement(&mut self, statement: &ForStatement<'a>) {
        self.scopes.push(HashMap::new());
        if let Some(init) = &statement.init {
            self.visit_for_statement_init(init);
        }
        self.pass(&statement.body);
        self.scopes.pop();
    }

    fn visit_for_of_statement(&mut self, statement: &ForOfStatement<'a>) {
        self.visit_expression(&statement.right);
        self.pass(&statement.body);
    }

    fn visit_for_in_statement(&mut self, statement: &ForInStatement<'a>) {
        self.visit_expression(&statement.right);
        self.pass(&statement.body);
    }

    fn visit_while_statement(&mut self, statement: &WhileStatement<'a>) {
        self.visit_expression(&statement.test);
        self.pass(&statement.body);
    }

    fn visit_do_while_statement(&mut self, statement: &DoWhileStatement<'a>) {
        self.pass(&statement.body);
    }

    fn visit_labeled_statement(&mut self, statement: &LabeledStatement<'a>) {
        self.pass(&statement.body);
    }

    fn visit_switch_statement(&mut self, statement: &SwitchStatement<'a>) {
        self.visit_expression(&statement.discriminant);
        self.ended |= Exits::found_in(|exits| {
            for case in &statement.cases {
                exits.visit_switch_case(case);
            }
        });
    }

    fn visit_try_statement(&mut self, statement: &TryStatement<'a>) {
        // A `return` in `finally` drops the error, as a `catch` may.
        let finalizer = statement.finalizer.as_deref();
        let dropped = finalizer
            .is_some_and(|block| Exits::found_in(|exits| exits.visit_block_statement(block)));
        if let Some(handler) = &statement.handler {
            if let Some(finalizer) = finalizer {
                self.visit_block_statement(finalizer);
            }
            self.ended |= Exits::found_in(|exits| {
                exits.visit_block_statement(&statement.block);
                exits.visit_catch_clause(handler);
            });
        } else if !dropped {
            self.visit_block_statement(&statement.block);
            if let Some(finalizer) = finalizer {
                self.visit_block_statement(finalizer);
            }
        }
        self.ended |= dropped;
    }

    fn visit_conditional_expression(&mut self, expression: &ConditionalExpression<'a>) {
        self.visit_expression(&expression.test);
        self.ended |= Exits::found_in(|exits| {
            exits.visit_expression(&expression.consequent);
            exits.visit_expression(&expression.alternate);
        });
    }

    fn visit_logical_expression(&mut self, expression: &LogicalExpression<'a>) {
        self.visit_expression(&expression.left);
        self.ended |= Exits::found_in(|exits| exits.visit_expression(&expression.right));
    }

    fn visit_function(&mut self, _function: &Function<'a>, _flags: ScopeFlags) {}

    fn visit_arrow_function_expression(&mut self, _arrow: &ArrowFunctionExpression<'a>) {}

    fn visit_class(&mut self, _class: &Class<'a>) {}

    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        // The pattern is left out: its defaults may not run.
        self.bind_others(&declarator.id);
        let Some(init) = &declarator.init else {
            return;
        };
        self.visit_expression(init);
        let kind = self.kind(init);
        match &declarator.id {
            BindingPattern::BindingIdentifier(id) => {
                self.bind(&id.name, kind);
            }
            BindingPattern::ObjectPattern(object) if kind == Kind::Queries => {
                for property in &object.properties {
                    let BindingPattern::BindingIdentifier(id) = &property.value else {
                        continue;
                    };
                    let kind = match literal_name(&property.key).as_deref() {
                        Some("container") => Kind::Container,
                        Some(name) => query_kind(name),
                        None => Kind::Other,
                    };
                    self.bind(&id.name, kind);
                }
            }
            _ => {}
        }
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        let settled = self.settled == Some(call.span);
        walk::walk_call_expression(self, call);
        self.ended |= is_skip(call);
        if is_render(call) {
            self.document = Kind::Document;
        }
        if self.file.is_foreign("act") && called_name(&call.callee) == Some("act") {
            self.run_act(call, settled);
        }
        if self.file.is_foreign("waitFor") && called_name(&call.callee) == Some("waitFor") {
            self.run_polled(call, settled);
        }
        if let Some(name) = called_name(&call.callee) {
            if ThrowingQuery::is_testing_library(name) {
                if name.starts_with("get") {
                    self.ran.queries.push(self.throw);
                } else if settled {
                    self.ran.queries.push(Throw::Later);
                }
            }
        }
        let is_lost = self.file.has_async_events && !settled;
        if !self.polled
            && !is_lost
            && self.file.is_foreign("fireEvent")
            && is_fire_event(&call.callee)
        {
            let target = call.arguments.first().and_then(Argument::as_expression);
            match target.map(|target| self.kind(target)) {
                Some(Kind::Element) => self.ran.fails = true,
                Some(Kind::Parameter(index)) => {
                    let throw = if self.file.has_async_events {
                        Throw::Later
                    } else {
                        self.throw
                    };
                    self.ran.fires.push((index, throw));
                }
                _ => {}
            }
        }
        self.record_call(call, settled);
    }

    fn visit_static_member_expression(&mut self, member: &StaticMemberExpression<'a>) {
        walk::walk_static_member_expression(self, member);
        self.read_member(&member.object);
    }

    fn visit_computed_member_expression(&mut self, member: &ComputedMemberExpression<'a>) {
        walk::walk_computed_member_expression(self, member);
        self.read_member(&member.object);
    }

    fn visit_chain_expression(&mut self, chain: &ChainExpression<'a>) {
        // What follows a `?.` runs only when there is something before it.
        if let Some(before) = before_optional(chain) {
            self.visit_expression(before);
        }
        if let ChainElement::CallExpression(call) = &chain.expression {
            self.ended |= is_skip(call);
        }
    }

    fn visit_assignment_expression(&mut self, assignment: &AssignmentExpression<'a>) {
        // Writing a member is no use the rule reads; reaching its object is.
        if let Some(member) = assignment.left.as_member_expression() {
            self.visit_expression(member.object());
        }
        // `a ??= b` may leave `b` alone.
        if !assignment.operator.is_logical() {
            self.visit_expression(&assignment.right);
        }
    }
}
