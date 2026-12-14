use super::to_dropeffect;
use crate::core::utils::files::DropEffect;
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE};

#[test]
fn drop_effects_map_to_the_ole_cursor_effects() {
    assert_eq!(to_dropeffect(Some(DropEffect::Move)), DROPEFFECT_MOVE);
    assert_eq!(to_dropeffect(Some(DropEffect::Copy)), DROPEFFECT_COPY);
    assert_eq!(to_dropeffect(None), DROPEFFECT(0));
}
