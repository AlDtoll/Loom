use super::*;

pub struct Rearranged {
    pub before: u32,
    pub order: Vec<Range<u32>>,
    pub lists: Vec<InstanceId>,
}

struct Edit {
    list: u32,
    id: InstanceId,
    window: rows::Window,
    kept: Vec<Range<u32>>,
    dropped: Vec<Range<u32>>,
    added: Vec<(u32, u32)>,
}

struct Placed {
    at: u32,
    edit: usize,
    rows: Range<u32>,
}

const DROPPED: u32 = u32::MAX;

impl Edit {
    fn between(instances: &[Instance], list: &rows::List, id: InstanceId, window: rows::Window) -> Self {
        let mut edit = Self {
            list: list.instance,
            id,
            kept: Vec::new(),
            dropped: Vec::new(),
            added: Vec::new(),
            window: rows::Window::default(),
        };
        let mut wanted = window.indices().peekable();
        let mut at = list.instance as usize + 1;
        while let Some(row) = instances.get(at).filter(|row| row.parent == Some(list.instance)) {
            let start = at;
            at += 1;
            while instances
                .get(at)
                .is_some_and(|i| i.parent.is_some_and(|p| p > list.instance))
            {
                at += 1;
            }
            let index = row.row_index.unwrap_or_default();
            while let Some(new) = wanted.next_if(|&new| new < index) {
                edit.added.push((start as u32, new));
            }
            let rows = start as u32..at as u32;
            match wanted.next_if_eq(&index) {
                Some(_) => edit.kept.push(rows),
                None => edit.dropped.push(rows),
            }
        }
        edit.added.extend(wanted.map(|new| (at as u32, new)));
        edit.window = window;
        edit
    }

    fn changes(&self) -> bool {
        !self.added.is_empty() || !self.dropped.is_empty()
    }
}

struct Marks {
    arena: crate::values::ArenaMark,
    instances: usize,
    properties: usize,
    locals: usize,
    watches: usize,
    consumers: usize,
}

impl FrameState {
    fn marks(&self) -> Marks {
        Marks {
            arena: self.arena.mark(),
            instances: self.instances.len(),
            properties: self.properties.len(),
            locals: self.locals.len(),
            watches: self.watches.len(),
            consumers: self.dependencies.len(),
        }
    }

    fn return_to(&mut self, marks: Marks) {
        self.arena.rewind(marks.arena);
        self.instances.truncate(marks.instances);
        self.properties.truncate(marks.properties);
        self.locals.truncate(marks.locals);
        self.watches.truncate(marks.watches);
        self.dependencies.truncate(marks.consumers);
        self.lists
            .retain(|_, list| (list.instance as usize) < marks.instances);
    }

    fn arrange(&mut self, order: &[Range<u32>], count: usize) -> Vec<u32> {
        let mut moved = vec![DROPPED; self.instances.len()];
        let mut next = 0;
        for at in order.iter().cloned().flatten() {
            moved[at as usize] = next;
            next += 1;
        }
        let place = |at: u32| Some(moved[at as usize]).filter(|&to| to != DROPPED);
        let mut instances = Vec::with_capacity(count);
        let mut properties = Vec::with_capacity(self.properties.len());
        let mut locals = Vec::with_capacity(self.locals.len());
        let mut shifts = vec![0; order.len()];
        for (range, shift) in order.iter().zip(&mut shifts) {
            let items = &self.instances[range.start as usize..range.end as usize];
            let span = |of: fn(&Instance) -> TableRange| {
                let mut used = items.iter().map(of).filter(|r| r.count > 0);
                let first = used.next().unwrap_or_default();
                let last = used.next_back().unwrap_or(first);
                first.start..last.start + last.count
            };
            let (used, scopes) = (span(|i| i.properties), span(|i| i.locals));
            *shift = properties.len() as i64 - i64::from(used.start);
            let step = locals.len() as i64 - i64::from(scopes.start);
            let shifted = |range: TableRange, by: i64| match range.count {
                0 => TableRange::default(),
                count => TableRange {
                    start: (i64::from(range.start) + by) as u32,
                    count,
                },
            };
            properties.extend_from_slice(&self.properties[used.start as usize..used.end as usize]);
            locals.extend_from_slice(&self.locals[scopes.start as usize..scopes.end as usize]);
            instances.extend(items.iter().map(|item| Instance {
                parent: item.parent.and_then(place),
                properties: shifted(item.properties, *shift),
                locals: shifted(item.locals, step),
                ..*item
            }));
        }
        let mut offsets = vec![0; self.instances.len()];
        for (range, &shift) in order.iter().zip(&shifts) {
            offsets[range.start as usize..range.end as usize].fill(shift);
        }
        let follow = |instance: u32, property: usize| {
            let to = place(instance)?;
            Some((to, (property as i64 + offsets[instance as usize]) as usize))
        };
        self.dependencies.follow(follow);
        self.watches.retain_mut(|watch| {
            let to = follow(watch.instance, watch.property);
            (watch.instance, watch.property) = to.unwrap_or_default();
            to.is_some()
        });
        self.watches.sort_by_key(|watch| watch.property);
        self.lists.retain(|_, list| {
            let to = place(list.instance);
            list.instance = to.unwrap_or_default();
            to.is_some()
        });
        self.instances = instances;
        self.properties = properties;
        self.locals = locals;
        moved
    }
}

impl Turn<'_, '_> {
    fn add_window(&mut self, edit: usize, plan: &Edit, placed: &mut Vec<Placed>) -> Result<()> {
        let list = self.state.lists.get(&plan.id).ok_or(Error::InvalidReference)?;
        let items = list.items;
        let owner = self.state.instances[plan.list as usize];
        let node = *self
            .doc
            .tree
            .node(owner.node)
            .ok_or(Error::InvalidReference)?;
        let mut scope = owner
            .locals
            .slice(&self.state.locals)
            .ok_or(Error::InvalidReference)?
            .to_vec();
        let mut depth = 0;
        let mut above = owner.parent;
        while let Some(at) = above {
            let instance = &self.state.instances[at as usize];
            depth += usize::from(instance.row_index.is_none());
            above = instance.parent;
        }
        for run in plan.added.chunk_by(|a, b| a.0 == b.0) {
            let start = self.state.instances.len() as u32;
            let rows = run.iter().map(|&(_, row)| row);
            self.add_rows(plan.list, node, items, &mut scope, depth, rows)?;
            placed.push(Placed {
                at: run[0].0,
                edit,
                rows: start..self.state.instances.len() as u32,
            });
        }
        Ok(())
    }
}

fn ordered(count: u32, edits: &[Edit], mut placed: Vec<Placed>) -> Vec<Range<u32>> {
    placed.sort_by_key(|p| (p.at, std::cmp::Reverse(p.edit)));
    let mut dropped: Vec<_> = edits.iter().flat_map(|e| e.dropped.iter().cloned()).collect();
    dropped.sort_unstable_by_key(|range| range.start);
    dropped.push(count..count);
    let mut order: Vec<Range<u32>> = Vec::with_capacity(2 * (placed.len() + dropped.len()));
    let mut from = 0;
    let mut placed = placed.into_iter().peekable();
    for gap in dropped {
        while let Some(block) = placed.next_if(|block| block.at <= gap.start) {
            order.extend([from..block.at, block.rows]);
            from = block.at;
        }
        order.push(from..gap.start);
        from = gap.end;
    }
    order.retain(|range| !range.is_empty());
    order
}

impl Session<'_> {
    pub(super) fn update_windows(&mut self, events: &[Event<'_>]) -> Result<()> {
        let revision = self
            .revision
            .checked_add(1)
            .ok_or(Error::Limit("revision"))?;
        let mut budget = Budget::frame();
        let mut windows = HashMap::new();
        for event in events {
            let (id, range, retained) = match event {
                Event::Rows(id, range) => (*id, range, &[][..]),
                Event::RowsWith(id, range, retained) => (*id, range, *retained),
                _ => return Err(Error::InvalidReference),
            };
            budget.charge(1 + retained.len())?;
            let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
            let window = rows::Window::checked(list.count, range.clone(), retained)?;
            windows.insert(id, (list.instance, window));
        }
        let mut windows: Vec<_> = windows.into_iter().collect();
        windows.sort_unstable_by_key(|(_, (at, _))| *at);
        let mut edits: Vec<Edit> = Vec::with_capacity(windows.len());
        for (id, (at, window)) in windows {
            if edits.iter().any(|e| e.dropped.iter().any(|rows| rows.contains(&at))) {
                continue;
            }
            let list = &self.frame.lists[&id];
            budget.charge(window.range.len() + window.retained.len())?;
            edits.push(Edit::between(&self.frame.instances, list, id, window));
        }
        let count = self.frame.instances.len();
        let leaving = edits.iter().flat_map(|e| &e.dropped).map(|r| r.len()).sum();
        let marks = self.frame.marks();
        self.frame.leaving = leaving;
        let mut turn = Turn {
            ids: Identities::new(self.next_identity),
            windows: HashMap::new(),
            budget,
            animation_ms: 0,
            action_steps: 0,
            handler_depth: 0,
            exclusive: None,
            prior: None,
            target: None,
            doc: &self.document,
            hosts: &self.hosts,
            trust: self.trust,
            state: &mut self.frame,
        };
        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut placed = Vec::new();
            for (at, edit) in edits.iter().enumerate() {
                turn.add_window(at, edit, &mut placed)?;
            }
            turn.budget.check_time()?;
            Ok((placed, turn.ids.next()))
        }))
        .unwrap_or(Err(Error::PageFault));
        self.frame.leaving = 0;
        let (placed, next_identity) = match built {
            Ok(built) => built,
            Err(error) => {
                self.frame.return_to(marks);
                return Err(error);
            }
        };
        self.next_identity = next_identity;
        self.frame.reused.clear();
        let mut news = Rearranged {
            before: count as u32,
            order: std::iter::once(0..count as u32).collect(),
            lists: edits.iter().filter(|edit| edit.changes()).map(|edit| edit.id).collect(),
        };
        if !news.lists.is_empty() {
            let order = ordered(count as u32, &edits, placed);
            let left = self.frame.instances.len() - leaving;
            let moved = self.frame.arrange(&order, left);
            for rows in edits.iter().flat_map(|e| &e.kept).filter(|rows| rows.len() > 1) {
                let start = moved[rows.start as usize];
                if start != DROPPED {
                    let end = moved[rows.end as usize - 1];
                    self.frame.reused.push(start + 1..end + 1);
                }
            }
            self.frame.local_plan = None;
            news.order = order;
        }
        for edit in edits {
            if let Some(list) = self.frame.lists.get_mut(&edit.id) {
                list.window = edit.window;
            }
        }
        self.frame.changed = None;
        self.frame.rearranged = Some(news);
        if !self.projecting {
            self.frame.effects.clear();
            self.frame.animation_ms = 0;
        }
        self.revision = revision;
        Ok(())
    }
}
