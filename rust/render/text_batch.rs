use crate::desktop::runtime_render::resources::{Face, Span};

fn style(face: Face<'_>, gap: f32, kern: f32) -> super::Style {
    let family = face.family.split('\0').next().unwrap_or("");
    super::text_style(
        family,
        face.size,
        face.weight,
        face.flags,
        face.color,
        gap,
        kern,
    )
}

pub(in crate::desktop) fn push(text: &str, span: &Span<'_>) {
    let style = style(span.face, span.gap, span.kern);
    if text.contains('\0') {
        super::push(&text.replace('\0', " "), style);
    } else {
        super::push(text, style);
    }
}

pub(in crate::desktop) fn base(face: Face<'_>) {
    let base = style(face, 0., 0.);
    super::STATE.with_borrow_mut(|state| state.base = Some(base));
}

pub(in crate::desktop) fn shape(
    source: &str,
    face: Face<'_>,
    kern: f32,
) -> std::rc::Rc<[super::LoomTextCluster]> {
    let plain;
    let source = if source.contains('\0') {
        plain = source.replace('\0', " ");
        plain.as_str()
    } else {
        source
    };
    let family = face.family.split('\0').next().unwrap_or("");
    let borrowed = super::loom_ink_begin();
    let count = super::shape_paragraph(source, family, face.size, face.weight, face.flags, kern);
    let shaped = super::STATE.with_borrow(|s| std::rc::Rc::from(&s.clusters[..count as usize]));
    if borrowed {
        super::loom_ink_end();
    }
    shaped
}

pub(in crate::desktop) fn has_line(handle: u32, line: u32) -> bool {
    super::STATE.with_borrow(|state| {
        state
            .blocks
            .get(&handle)
            .is_some_and(|block| (line as usize) < block.lines.len())
    })
}

pub(in crate::desktop) fn release(handle: u32) {
    let _ = super::STATE.try_with(|_| super::loom_text_free(handle));
}
