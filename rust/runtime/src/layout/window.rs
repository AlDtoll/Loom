use super::box_model::Size;
use super::page::{PageLayout, TextHost};
use super::style::flag;
use super::tree::{Kind, NIL, Tree};
use crate::identity::InstanceId;
use crate::model::Value;
use crate::session::{Event, Session};
use crate::values::{Error, Result};
use std::ops::Range;

const STANDARD_AHEAD: f64 = 0.5;
const ROW_PADDING: f64 = 0.25;
const LEAST_KEPT: f64 = 1.5;
const KEEP_SLACK: f64 = 0.5;
const PINNED_ROWS: usize = 160;
const SETTLING_ROUNDS: usize = 10_000;
const PUBLISHING_ROUNDS: usize = 4;

#[derive(Clone, Copy, Default)]
pub(super) struct Margins {
    list: Option<f64>,
    grid: Option<f64>,
}

impl Margins {
    pub fn read(session: &Session<'_>) -> Result<Self> {
        let values = session.values();
        let Some(Value::Record(meta)) = session.document().meta else {
            return Ok(Self::default());
        };
        let (keys, fields) = values.record(meta)?;
        let mut margins = Self::default();
        for (&key, &field) in keys.iter().zip(fields) {
            let margin = values.double(field).filter(|m| m.is_finite() && *m >= 0.0);
            match values.string(key)? {
                "lazyMargin" => margins.list = margin,
                "lazyGridMargin" => margins.grid = margin,
                _ => {}
            }
        }
        Ok(margins)
    }

    fn ahead(self, grid: bool) -> f64 {
        let asked = if grid { self.grid.or(self.list) } else { self.list };
        asked.map_or(STANDARD_AHEAD, |a| a.max(ROW_PADDING))
    }
}

struct Window {
    top: f64,
    length: f64,
}

struct PinnedRow {
    row: u32,
    identity: InstanceId,
    list: u32,
    y: f64,
}

pub(super) struct Pin {
    scroll: u32,
    offset: f64,
    edge: bool,
    furthest: f64,
    rows: Vec<PinnedRow>,
}

fn position(tree: &Tree, scroll: u32) -> f64 {
    let offset = tree.offset(scroll);
    if tree.n(scroll).kind == Kind::HScroll { offset.x } else { offset.y }
}

fn furthest(tree: &Tree, scroll: u32) -> f64 {
    if tree.n(scroll).kind == Kind::HScroll {
        (tree.content(scroll).width - tree.n(scroll).frame.width).max(0.0)
    } else {
        tree.max_offset(scroll)
    }
}

fn list_place(tree: &Tree, rows: u32) -> Option<(u32, f64)> {
    let list = tree.host(rows)?;
    let across = tree.n(list).kind == Kind::HList;
    let padding = tree.style(list).padding;
    let mut place = if across { padding.leading } else { padding.top };
    let mut node = list;
    loop {
        let frame = tree.n(node).frame;
        place += if across { frame.x } else { frame.y };
        let parent = tree.host(node)?;
        let kind = tree.n(parent).kind;
        if matches!(kind, Kind::Scroll | Kind::HScroll) {
            let fits = (kind == Kind::HScroll) == across && !tree.is_pager(parent);
            return fits.then_some((parent, place));
        }
        node = parent;
    }
}

fn window(tree: &Tree, rows: u32, viewport: Size) -> Option<Window> {
    let list = tree.host(rows)?;
    let state = tree.rows(rows);
    if state.count() == 0 || state.offsets.len() != state.count() {
        return None;
    }
    let across = tree.n(list).kind == Kind::HList;
    let padding = tree.style(list).padding;
    let mut origin = if across { padding.leading } else { padding.top };
    let mut node = list;
    let mut scroll = None;
    loop {
        let frame = tree.n(node).frame;
        origin += if across { frame.x } else { frame.y };
        let Some(parent) = tree.host(node) else { break };
        if tree.n(parent).kind == if across { Kind::HScroll } else { Kind::Scroll } {
            scroll = Some(parent);
            break;
        }
        node = parent;
    }
    let (width, height) = scroll.map_or((viewport.width, viewport.height), |s| {
        let frame = tree.n(s).frame;
        (frame.width, frame.height)
    });
    Some(Window {
        top: scroll.map_or(0.0, |s| position(tree, s)) - origin,
        length: if across { width } else { height },
    })
}

fn is_grid(tree: &Tree, rows: u32) -> bool {
    tree.host(rows).is_some_and(|list| tree.style(list).has(flag::GRID))
}

fn first_row(tree: &Tree, rows: u32, from: f64) -> usize {
    let state = tree.rows(rows);
    if from >= state.total && state.total > 0.0 {
        return state.count();
    }
    let row = state.offsets.partition_point(|&o| o <= from).saturating_sub(1);
    if is_grid(tree, rows) { state.row_start(row) } else { row }
}

fn concealed(tree: &Tree, rows: u32) -> bool {
    let mut node = rows;
    while node != NIL {
        if tree.style(node).has(flag::HIDDEN) {
            return true;
        }
        node = tree.n(node).parent;
    }
    false
}

fn holds_scrolled(tree: &Tree, e: u32) -> bool {
    let scrolls = matches!(tree.n(e).kind, Kind::Scroll | Kind::HScroll);
    let rests = if tree.anchors_bottom(e) {
        tree.sticks_to_bottom(e)
    } else {
        let offset = tree.offset(e);
        offset.x == 0.0 && offset.y == 0.0
    };
    scrolls && !rests || tree.children(e).iter().any(|&c| holds_scrolled(tree, c))
}

fn first_kept(tree: &Tree, rows: u32, from: f64, asked: Option<f64>) -> usize {
    if asked.is_none() {
        return first_row(tree, rows, from);
    }
    let state = tree.rows(rows);
    let row = state.offsets.partition_point(|&o| o < from).saturating_sub(1);
    if is_grid(tree, rows) { state.row_start(row) } else { row }
}

fn kept(
    tree: &Tree,
    rows: u32,
    seen: &Window,
    now: Range<u32>,
    margins: Margins,
    asked: Option<f64>,
) -> Range<u32> {
    let grid = is_grid(tree, rows);
    let ahead = margins.ahead(grid);
    let (keep, slack) = match asked {
        None => ((ahead + 1.0).max(LEAST_KEPT), 0.0),
        Some(asked) => {
            let asked = if grid { asked.min(LEAST_KEPT) } else { asked };
            (ahead.max(asked.max(ROW_PADDING)), KEEP_SLACK)
        }
    };
    let bounds = |viewports: f64| {
        let first = first_kept(tree, rows, seen.top - seen.length * viewports, asked);
        let limit = seen.top + seen.length * (1.0 + viewports);
        let end = tree.rows(rows).offsets.partition_point(|&o| o <= limit);
        (first, end.max(first))
    };
    let loose = bounds(keep + slack);
    if now.start as usize >= loose.0 && now.end as usize <= loose.1 {
        return now;
    }
    let (first, end) = bounds(keep);
    let elements = &tree.rows(rows).elements;
    let mut left = now;
    while !left.is_empty() && (left.start as usize) < first {
        if holds_scrolled(tree, elements[left.start as usize]) {
            break;
        }
        left.start += 1;
    }
    while !left.is_empty() && left.end as usize > end {
        if holds_scrolled(tree, elements[left.end as usize - 1]) {
            break;
        }
        left.end -= 1;
    }
    left
}

fn wanted(
    tree: &Tree,
    rows: u32,
    seen: Option<&Window>,
    now: Range<u32>,
    margins: Margins,
) -> Range<u32> {
    let state = tree.rows(rows);
    let count = state.count();
    let Some(seen) = seen else {
        return 0..count as u32;
    };
    let ahead = margins.ahead(is_grid(tree, rows));
    let first = first_row(tree, rows, seen.top - seen.length * ahead);
    let limit = seen.top + seen.length * (1.0 + ahead);
    if state.estimate == 0.0 && now.is_empty() {
        let shown = state.offsets.get(first).is_some_and(|&o| o <= limit);
        return if shown { first as u32..first as u32 + 1 } else { now };
    }
    let end = state.offsets.partition_point(|&o| o <= limit);
    if first >= end {
        return now;
    }
    let next = first as u32..end as u32;
    if now.is_empty() || now.end < next.start || now.start > next.end {
        return next;
    }
    now.start.min(next.start)..now.end.max(next.end)
}

impl PageLayout {
    fn row_top(&self, pin: &PinnedRow, scroll: u32) -> Option<f64> {
        let tree = &self.layout.tree;
        if !tree.is_live(pin.list) || !tree.is_lazy(pin.list) {
            return None;
        }
        let (own, top) = list_place(tree, pin.list)?;
        let state = tree.rows(pin.list);
        if own != scroll {
            return None;
        }
        if pin.row == pin.list {
            return Some(top + state.total);
        }
        if !tree.is_live(pin.row) || self.identity(pin.row) != pin.identity {
            return None;
        }
        let index = tree.n(pin.row).row as usize;
        let placed = state.elements.get(index) == Some(&pin.row);
        placed.then(|| state.offsets.get(index).map(|o| top + o)).flatten()
    }

    pub(super) fn pins(&self, viewport: Size, limit: usize, except: &[Pin]) -> Vec<Pin> {
        let tree = &self.layout.tree;
        let mut pins: Vec<Pin> = Vec::new();
        for &rows in &self.lists {
            let state = tree.rows(rows);
            let count = state.count();
            let placed = count > 0
                && state.offsets_placed
                && state.offsets.len() == count
                && state.heights.len() == count;
            if !placed || concealed(tree, rows) {
                continue;
            }
            let Some((scroll, top)) = list_place(tree, rows) else { continue };
            if except.iter().any(|p| p.scroll == scroll) {
                continue;
            }
            let Some(seen) = window(tree, rows, viewport).filter(|w| w.length.is_finite()) else {
                continue;
            };
            let at = pins.iter().position(|p| p.scroll == scroll).unwrap_or_else(|| {
                let offset = position(tree, scroll);
                pins.push(Pin {
                    scroll,
                    offset,
                    edge: if tree.anchors_bottom(scroll) {
                        tree.sticks_to_bottom(scroll)
                    } else {
                        offset <= 0.5
                    },
                    furthest: furthest(tree, scroll),
                    rows: Vec::new(),
                });
                pins.len() - 1
            });
            let pin = &mut pins[at].rows;
            let (first, last) = (seen.top, seen.top + seen.length);
            let grid = is_grid(tree, rows);
            let low = state.offsets.partition_point(|&o| o < first).saturating_sub(1);
            let mut index = if grid { state.row_start(low) } else { low };
            while index < count && state.offsets[index] < last && pin.len() < limit {
                let (row, height) = (state.elements[index], state.heights[index]);
                let shown = height > 0.5 && state.offsets[index] + height > first + 0.5;
                if row != NIL && shown && !(grid && state.section_start(index).1) {
                    pin.push(PinnedRow {
                        row,
                        identity: self.identity(row),
                        list: rows,
                        y: top + state.offsets[index],
                    });
                }
                index += 1;
            }
            if limit != 1 || !pin.is_empty() || first < 0.0 {
                continue;
            }
            if first >= state.total {
                pin.push(PinnedRow {
                    row: rows,
                    identity: self.identity(rows),
                    list: rows,
                    y: top + state.total,
                });
                continue;
            }
            let low = state.offsets.partition_point(|&o| o <= first).saturating_sub(1);
            let index = if grid { state.row_start(low) } else { low };
            let row = state.elements[index];
            if row != NIL {
                pin.push(PinnedRow {
                    row,
                    identity: self.identity(row),
                    list: rows,
                    y: top + state.offsets[index],
                });
            }
        }
        for pin in &mut pins {
            pin.rows.sort_by(|a, b| a.y.total_cmp(&b.y));
        }
        pins
    }

    pub(super) fn restore(&mut self, pin: &mut Pin) -> bool {
        if pin.edge || !self.layout.tree.is_live(pin.scroll) {
            return false;
        }
        let found = pin
            .rows
            .iter()
            .enumerate()
            .find_map(|(i, row)| self.row_top(row, pin.scroll).map(|y| (i, y)));
        let Some((index, y)) = found else { return false };
        let tree = &mut self.layout.tree;
        let limit = furthest(tree, pin.scroll);
        let across = tree.n(pin.scroll).kind == Kind::HScroll;
        let beyond = tree.scroll(pin.scroll).is_some_and(|s| s.elastic)
            && (pin.offset < 0.0 || pin.offset > pin.furthest + 0.5);
        let mut target = pin.offset + (y - pin.rows[index].y);
        if !beyond {
            target = target.max(0.0).min(limit);
        }
        let bottom = tree.anchors_bottom(pin.scroll);
        let scroll = tree.own_scroll(pin.scroll);
        if across {
            scroll.offset.x = target;
        } else {
            scroll.offset.y = target;
            if bottom {
                scroll.sticks_to_bottom = target >= limit - 0.5;
            }
        }
        pin.rows.swap(0, index);
        pin.rows.truncate(1);
        true
    }

    fn ask(
        &self,
        session: &Session<'_>,
        viewport: Size,
        releases: bool,
    ) -> Vec<(InstanceId, Range<u32>)> {
        let tree = &self.layout.tree;
        let mut asked = Vec::new();
        for &rows in &self.lists {
            let id = self.identity(rows);
            let Some((count, now)) = session.lazy_rows(id) else { continue };
            if count == 0 || concealed(tree, rows) {
                continue;
            }
            let seen = window(tree, rows, viewport);
            let left = match &seen {
                Some(seen) if releases && !now.is_empty() => {
                    kept(tree, rows, seen, now.clone(), self.margins, self.row_keep)
                }
                _ => now.clone(),
            };
            let next = wanted(tree, rows, seen.as_ref(), left, self.margins);
            if next != now {
                asked.push((id, next));
            }
        }
        asked
    }

    pub fn show<H: TextHost>(
        &mut self,
        session: &mut Session<'_>,
        host: &mut H,
        viewport: Size,
    ) -> Result<()> {
        self.show_rows(session, host, viewport)?;
        for _ in 0..PUBLISHING_ROUNDS {
            if self.targets.is_empty() || !self.publish(session)? {
                break;
            }
            self.show_rows(session, host, viewport)?;
        }
        Ok(())
    }

    fn show_rows<H: TextHost>(
        &mut self,
        session: &mut Session<'_>,
        host: &mut H,
        viewport: Size,
    ) -> Result<()> {
        let mut held = std::mem::take(&mut self.held);
        for pin in &mut held {
            if self.layout.tree.is_live(pin.scroll) {
                pin.offset = position(&self.layout.tree, pin.scroll);
            }
        }
        self.learn(session, false)?;
        self.layout(session, host, viewport)?;
        held.retain_mut(|pin| self.restore(pin));
        let mut releases = true;
        for _ in 0..SETTLING_ROUNDS {
            let asked = self.ask(session, viewport, releases);
            releases = false;
            if asked.is_empty() {
                self.held = self.pins(viewport, PINNED_ROWS, &[]);
                return Ok(());
            }
            for (id, range) in asked {
                session.step(&[Event::Rows(id, range)])?;
            }
            let mut pins = self.pins(viewport, 1, &held);
            self.learn(session, true)?;
            self.layout(session, host, viewport)?;
            for pin in held.iter_mut().chain(&mut pins) {
                self.restore(pin);
            }
        }
        Err(Error::Limit("row rounds"))
    }
}
