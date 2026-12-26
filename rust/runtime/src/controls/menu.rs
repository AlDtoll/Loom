use super::keyboard::{COMMAND, CONTROL, OPTION, SHIFT};

#[derive(Debug)]
pub struct MenuEntry<'a> {
    pub searchable: &'a str,
    pub equivalent: &'a str,
    pub enabled: bool,
    pub separator: bool,
    pub inert: bool,
    pub submenu: bool,
}

impl MenuEntry<'_> {
    fn selectable(&self) -> bool {
        !self.separator && !self.inert
    }
}

pub fn step(
    entries: &[MenuEntry<'_>],
    selected: Option<usize>,
    forward: bool,
    wrap: bool,
) -> Option<usize> {
    let mut current = selected;
    for _ in entries {
        let next = match (current, forward) {
            (None, true) => Some(0),
            (None, false) => entries.len().checked_sub(1),
            (Some(at), true) => at.checked_add(1),
            (Some(at), false) => at.checked_sub(1),
        };
        current = if let Some(i) = next.filter(|i| *i < entries.len()) {
            Some(i)
        } else if wrap {
            if forward {
                Some(0)
            } else {
                entries.len().checked_sub(1)
            }
        } else {
            return selected;
        };
        let entry = &entries[current?];
        if entry.selectable() && (!wrap || entry.enabled) {
            return current;
        }
    }
    None
}

pub fn equivalent(entries: &[MenuEntry<'_>], key: &str) -> Option<usize> {
    entries
        .iter()
        .rposition(|e| e.selectable() && e.enabled && e.equivalent == key)
}

fn return_selection(
    entries: &[MenuEntry<'_>],
    selected: Option<usize>,
    flags: u32,
    repeat: bool,
) -> Option<usize> {
    let mut prefix = String::new();
    for (flag, glyph) in [(CONTROL, '⌃'), (OPTION, '⌥'), (SHIFT, '⇧'), (COMMAND, '⌘')] {
        if flags & flag != 0 {
            prefix.push(glyph);
        }
    }
    if let Some(row) = entries.iter().position(|e| {
        e.enabled
            && e.selectable()
            && !e.submenu
            && matches!(e.equivalent.strip_prefix(&prefix), Some("↩" | "⌤"))
    }) {
        return (!repeat).then_some(row);
    }
    selected.filter(|&i| {
        prefix.is_empty() && entries.get(i).is_some_and(|e| e.selectable() && e.enabled)
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum MenuAction<'a> {
    Pass,
    Consume,
    Close,
    Back(usize),
    Activate(usize),
    Shortcut(&'a str),
    Search(Option<usize>),
    Select(Option<usize>),
}

#[derive(Default, Debug)]
pub struct MenuKey<'a> {
    pub name: &'a str,
    pub characters: &'a str,
    pub flags: u32,
    pub repeat: bool,
    pub return_flags: Option<u32>,
    pub shortcut: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuTextUnavailable;

pub trait MenuText {
    fn typed<'a>(&self, characters: &'a str) -> Result<&'a str, MenuTextUnavailable>;
    fn find(
        &self,
        entries: &[MenuEntry<'_>],
        query: &str,
        enabled_only: bool,
    ) -> Result<Option<usize>, MenuTextUnavailable>;
}

pub struct AsciiMenuText;
impl MenuText for AsciiMenuText {
    fn typed<'a>(&self, characters: &'a str) -> Result<&'a str, MenuTextUnavailable> {
        if !characters.is_ascii() {
            return Err(MenuTextUnavailable);
        }
        Ok(characters.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
    }
    fn find(
        &self,
        entries: &[MenuEntry<'_>],
        query: &str,
        enabled_only: bool,
    ) -> Result<Option<usize>, MenuTextUnavailable> {
        if !query.is_ascii() {
            return Err(MenuTextUnavailable);
        }
        for (i, e) in entries.iter().enumerate() {
            if !e.selectable() || enabled_only && !e.enabled {
                continue;
            }
            if !e.searchable.is_ascii() {
                return Err(MenuTextUnavailable);
            }
            if e.searchable
                .as_bytes()
                .get(..query.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(query.as_bytes()))
            {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }
}
pub struct MenuKeyboard {
    submenus: bool,
    query: String,
    typed_at: f64,
}

impl MenuKeyboard {
    pub fn new(submenus: bool) -> Self {
        Self {
            submenus,
            query: String::new(),
            typed_at: f64::NEG_INFINITY,
        }
    }

    pub fn type_text(
        &mut self,
        rules: &impl MenuText,
        text: &str,
        clock: f64,
        entries: &[MenuEntry<'_>],
        selected: Option<usize>,
    ) -> Result<MenuAction<'static>, MenuTextUnavailable> {
        let old_query = (clock - self.typed_at >= 0.3 && !self.query.is_empty())
            .then(|| std::mem::take(&mut self.query));
        let result = self.press(
            rules,
            MenuKey {
                name: if text == " " { "space" } else { "" },
                characters: text,
                ..Default::default()
            },
            entries,
            selected,
            None,
            None,
            false,
        );
        let result = match result {
            Ok(value) => value,
            Err(error) => {
                if let Some(old) = old_query {
                    self.query = old;
                }
                return Err(error);
            }
        };
        if matches!(result, MenuAction::Search(_)) {
            self.typed_at = clock;
        }
        Ok(match result {
            MenuAction::Search(i) => MenuAction::Search(i),
            MenuAction::Consume => MenuAction::Consume,
            _ => MenuAction::Pass,
        })
    }

    pub fn press<'a>(
        &mut self,
        rules: &impl MenuText,
        key: MenuKey<'a>,
        entries: &[MenuEntry<'_>],
        selected: Option<usize>,
        hovered: Option<usize>,
        parent: Option<usize>,
        rtl: bool,
    ) -> Result<MenuAction<'a>, MenuTextUnavailable> {
        if self.submenus {
            if key.name == "escape" || key.name == if rtl { "right" } else { "left" } {
                if let Some(row) = parent {
                    self.query.clear();
                    return Ok(MenuAction::Back(row));
                }
            } else if key.name == "left" || key.name == "right" {
                let Some(row) = selected
                    .or(hovered)
                    .filter(|&i| entries.get(i).is_some_and(|e| e.submenu))
                else {
                    return Ok(MenuAction::Consume);
                };
                self.query.clear();
                return Ok(MenuAction::Activate(row));
            }
        }
        if key.name == "escape" {
            return Ok(MenuAction::Close);
        }
        if key.name == "return" {
            return Ok(key
                .return_flags
                .and_then(|f| return_selection(entries, selected, f, key.repeat))
                .map_or(MenuAction::Consume, MenuAction::Activate));
        }
        if let Some(shortcut) = key.shortcut {
            return Ok(MenuAction::Shortcut(shortcut));
        }
        if key.flags & COMMAND == 0 {
            let typed = if key.name == "space" && !self.query.is_empty() {
                " "
            } else {
                rules.typed(key.characters)?
            };
            if !typed.is_empty() {
                let old_len = self.query.len();
                self.query.push_str(typed);
                match rules.find(entries, &self.query, self.submenus) {
                    Ok(i) => return Ok(MenuAction::Search(i)),
                    Err(error) => {
                        self.query.truncate(old_len);
                        return Err(error);
                    }
                }
            }
        }
        Ok(match key.name {
            "space" if key.flags & COMMAND == 0 => MenuAction::Consume,
            "up" | "down" => MenuAction::Select(step(
                entries,
                selected.or(hovered.filter(|_| self.submenus)),
                key.name == "down",
                self.submenus,
            )),
            _ => MenuAction::Pass,
        })
    }
}

pub fn can_present_popover(
    parent: bool,
    descendant: bool,
    has_superview: bool,
    anchor: bool,
    width: f64,
    height: f64,
) -> bool {
    parent
        && !descendant
        && !has_superview
        && anchor
        && width.is_finite()
        && height.is_finite()
        && width > 0.
        && height > 0.
}
