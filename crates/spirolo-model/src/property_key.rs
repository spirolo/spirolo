//! Property names used by the model and framework recognisers.

use std::borrow::Cow;

use oxc_ast::ast::PropertyKey;
use oxc_ast::StaticPropertyName;

/// An identifier or a string literal, including a bracketed string literal.
#[must_use]
pub fn string_name<'a>(key: &PropertyKey<'a>) -> Option<&'a str> {
    match key {
        PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
        PropertyKey::StaticStringLiteral(lit) | PropertyKey::StringLiteral(lit) => {
            lit.value.as_str()
        }
        _ => None,
    }
}

/// A statically known name, retaining the model's decimal spelling for numeric keys.
pub(crate) fn static_name<'a>(key: &PropertyKey<'a>) -> Option<Cow<'a, str>> {
    match key {
        PropertyKey::StaticNumericLiteral(lit) | PropertyKey::NumericLiteral(lit) => {
            Some(Cow::Owned(lit.value.to_string()))
        }
        _ => key.static_name().and_then(StaticPropertyName::into_cow_str),
    }
}

/// A statically known name written without brackets.
#[must_use]
pub fn literal_name<'a>(key: &PropertyKey<'a>) -> Option<Cow<'a, str>> {
    if key.is_computed() {
        return None;
    }
    static_name(key)
}
