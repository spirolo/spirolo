//! How Chai's assertions bear on a render: which hold on the `null` or the `[]` an empty
//! render leaves, and which fail on it. Every other Chai assertion is left unread.

use spirolo_model::{Assertion, Expectation};

/// The assertions chai-dom adds, called (`to.have.text('Offers')`) or read
/// (`to.be.visible`): plain, each fails on a missing element. Sorted.
const DOM_ASSERTIONS: &[&str] = &[
    "attr",
    "attribute",
    "checked",
    "class",
    "descendant",
    "descendants",
    "displayed",
    "focus",
    "html",
    "id",
    "style",
    "tagName",
    "text",
    "value",
    "visible",
];

/// The Chai absence form an assertion is, as a test spells it: one that holds on the `null`
/// or the `[]` a `queryBy*` / `queryAllBy*` subject leaves after an empty render. `None` for
/// any other assertion, and for the same form on another subject.
pub(super) fn query_absence(assertion: &Assertion) -> Option<&'static str> {
    if !assertion.subject_is_query {
        return None;
    }
    let matcher = assertion.matcher.as_deref()?;
    match (matcher, assertion.negated, assertion.argument.as_deref()) {
        ("equal", false, Some("null")) => Some("to.equal(null)"),
        ("null", false, _) => Some("to.be.null"),
        ("exist", true, _) => Some("to.not.exist"),
        ("length", false, Some("0")) => Some("to.have.length(0)"),
        _ => None,
    }
}

/// Whether an assertion of a test or a hook fails on an empty render: a plain chai-dom one,
/// or one that its subject is there ([`asserts_existence`]) on an element read off the render.
pub(super) fn anchors(assertion: &Assertion) -> bool {
    let Some(matcher) = assertion.matcher.as_deref() else {
        return false;
    };
    is_dom_anchor(matcher, assertion.negated)
        || ((assertion.subject_is_query || assertion.subject_is_call)
            && asserts_existence(matcher, assertion.negated, assertion.argument.as_deref()))
}

/// The same for an assertion a helper writes. Its subject is not known, so one that the
/// subject is there counts on any.
pub(super) fn expectation_anchors(expectation: &Expectation) -> bool {
    let Expectation {
        matcher,
        negated,
        argument,
    } = expectation;
    is_dom_anchor(matcher, *negated) || asserts_existence(matcher, *negated, argument.as_deref())
}

/// Whether an assertion is a plain chai-dom one.
fn is_dom_anchor(matcher: &str, negated: bool) -> bool {
    !negated && DOM_ASSERTIONS.binary_search(&matcher).is_ok()
}

/// Whether an assertion says its subject is not `null`: `to.exist`, `to.not.equal(null)` or
/// `to.not.be.null`.
fn asserts_existence(matcher: &str, negated: bool, argument: Option<&str>) -> bool {
    matches!(
        (matcher, negated, argument),
        ("exist", false, _) | ("equal", true, Some("null")) | ("null", true, _)
    )
}
