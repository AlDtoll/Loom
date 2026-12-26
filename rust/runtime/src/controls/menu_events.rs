#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    Key(u16),
    LeftDown,
    RightDown,
    OtherDown,
    LeftUp,
    RightUp,
    Moved,
    Entered,
    Exited,
    Wheel,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct MenuContext {
    pub hover: bool,
    pub consume_outside: bool,
    pub blocks_parent: bool,
    pub window_keyboard: bool,
    pub in_menu: bool,
    pub side_panel: bool,
    pub parent_event: bool,
    pub routed: bool,
    pub expanded: bool,
    pub in_expanded: bool,
    pub top: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuRoute {
    Pass,
    Swallow,
    Key { swallow_if_unhandled: bool },
    OutsideDrag,
    Close { swallow: bool },
    CloseAsync,
    CloseUnanimated { swallow: bool },
    CheckHover { swallow: bool },
}

pub fn outside_monitor(same_button: bool, drag: bool, up: bool) -> (bool, bool) {
    if !same_button {
        (false, false)
    } else if drag {
        (true, false)
    } else {
        (up, true)
    }
}

pub fn hands_off(
    blocks: bool,
    expanded: bool,
    in_expanded: bool,
    parent: bool,
    event: MenuEvent,
) -> bool {
    use MenuEvent::*;
    blocks
        && expanded
        && (in_expanded
            || parent && matches!(event, LeftDown | LeftUp | RightDown | RightUp | Key(53)))
}
pub fn route(
    event: MenuEvent,
    c: MenuContext,
    interacted: &mut bool,
    consume_keep_open: impl FnOnce() -> bool,
) -> MenuRoute {
    use MenuEvent::*;
    if c.side_panel {
        return MenuRoute::Pass;
    }
    let blocked = c.blocks_parent && c.parent_event;
    if c.routed
        && hands_off(
            c.blocks_parent,
            c.expanded,
            c.in_expanded,
            c.parent_event,
            event,
        )
    {
        return MenuRoute::Pass;
    }
    let passthrough = if blocked {
        MenuRoute::Swallow
    } else {
        MenuRoute::Pass
    };
    match event {
        Key(_) => {
            if c.parent_event && !c.window_keyboard || c.in_menu {
                MenuRoute::Key {
                    swallow_if_unhandled: blocked,
                }
            } else {
                MenuRoute::Pass
            }
        }
        LeftDown | RightDown | OtherDown => {
            if c.in_menu {
                return MenuRoute::Pass;
            }
            if c.consume_outside {
                return MenuRoute::OutsideDrag;
            }
            if c.hover {
                return MenuRoute::Close { swallow: blocked };
            }
            if event == RightDown && c.parent_event && !blocked || event == OtherDown {
                return MenuRoute::CloseUnanimated { swallow: blocked };
            }
            *interacted = true;
            passthrough
        }
        LeftUp | RightUp => {
            if event == LeftUp {
                let kept = consume_keep_open();
                if c.routed && c.top {
                    return if kept {
                        MenuRoute::Pass
                    } else {
                        MenuRoute::CloseAsync
                    };
                }
            }
            if c.in_menu {
                return MenuRoute::Pass;
            }
            if c.hover {
                return passthrough;
            }
            let was = *interacted;
            *interacted = true;
            if was {
                MenuRoute::Close { swallow: blocked }
            } else {
                passthrough
            }
        }
        Moved if !c.in_menu && c.hover => MenuRoute::CheckHover { swallow: blocked },
        Moved | Entered | Exited | Wheel => passthrough,
        Other => MenuRoute::Pass,
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WindowCandidate {
    pub is_self: bool,
    pub visible: bool,
    pub can_become_main: bool,
}
impl WindowCandidate {
    fn eligible(self) -> bool {
        !self.is_self && self.visible && self.can_become_main
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreMain {
    None,
    Previous,
    Key,
}

pub fn restore_main(
    took_main: bool,
    active: bool,
    current_is_self: bool,
    current_visible: bool,
    previous: Option<WindowCandidate>,
    key: Option<WindowCandidate>,
) -> RestoreMain {
    if !took_main || !active || !current_is_self && current_visible {
        return RestoreMain::None;
    }
    if previous.is_some_and(WindowCandidate::eligible) {
        RestoreMain::Previous
    } else if key.is_some_and(WindowCandidate::eligible) {
        RestoreMain::Key
    } else {
        RestoreMain::None
    }
}

#[derive(Default)]
pub struct KeepOpen {
    owner: Option<u64>,
}

impl KeepOpen {
    pub fn arm(&mut self, owners: &[u64], matches: impl Fn(u64) -> bool) {
        if let Some(id) = owners.iter().rev().copied().find(|id| matches(*id)) {
            self.owner = Some(id);
        }
    }
    pub fn consume(&mut self, id: u64) -> bool {
        if self.owner != Some(id) {
            return false;
        }
        self.owner = None;
        true
    }
    pub fn forget(&mut self, id: u64) {
        if self.owner == Some(id) {
            self.owner = None;
        }
    }
}

impl Default for MenuContext {
    fn default() -> Self {
        Self {
            hover: false,
            consume_outside: false,
            blocks_parent: false,
            window_keyboard: false,
            in_menu: false,
            side_panel: false,
            parent_event: false,
            routed: true,
            expanded: false,
            in_expanded: false,
            top: false,
        }
    }
}
