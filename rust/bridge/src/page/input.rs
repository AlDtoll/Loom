use loom_runtime::session::Input;

pub(super) fn packet<T>(bytes: &[u8], work: impl FnOnce(Input<'_>) -> Option<T>) -> Option<T> {
    loom_runtime::session::packet::page(bytes, work)?
}

pub(super) fn list(value: Input<'_>) -> Option<&[Input<'_>]> {
    match value {
        Input::List(items) => Some(items),
        _ => None,
    }
}

pub(super) fn number(value: Input<'_>) -> Option<f64> {
    match value {
        Input::Int(n) => Some(n as f64),
        Input::Double(n) => Some(n),
        _ => None,
    }
}

pub(super) fn integer<T: TryFrom<i64>>(value: Input<'_>) -> Option<T> {
    match value {
        Input::Int(n) => n.try_into().ok(),
        _ => None,
    }
}

pub(super) fn text(value: Input<'_>) -> Option<&str> {
    match value {
        Input::Text(s) => Some(s),
        _ => None,
    }
}
