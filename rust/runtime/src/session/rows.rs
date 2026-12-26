use super::*;

#[derive(Clone, Default)]
pub(super) struct Window {
    pub range: Range<u32>,
    pub retained: Vec<u32>,
}

impl Window {
    pub fn checked(count: u32, range: Range<u32>, retained: &[u32]) -> Result<Self> {
        if range.start > range.end
            || range.end > count
            || retained.len() > crate::values::COLLECTION_LIMIT
            || retained.iter().any(|&row| row >= count)
        {
            return Err(Error::InvalidReference);
        }
        let mut retained: Vec<_> = retained
            .iter()
            .copied()
            .filter(|i| !range.contains(i))
            .collect();
        retained.sort_unstable();
        retained.dedup();
        Ok(Self { range, retained })
    }

    fn clamp(mut self, count: u32) -> Self {
        self.range = self.range.start.min(count)..self.range.end.min(count);
        self.retained
            .truncate(self.retained.partition_point(|i| *i < count));
        self
    }

    fn indices(&self) -> impl Iterator<Item = u32> + '_ {
        let (before, after) = self
            .retained
            .split_at(self.retained.partition_point(|i| *i < self.range.start));
        before
            .iter()
            .copied()
            .chain(self.range.clone())
            .chain(after.iter().copied())
    }
}

pub(super) struct List {
    pub(super) count: u32,
    pub(super) window: Window,
    pub(super) instance: u32,
    pub(super) items: Value,
}

impl Turn<'_, '_> {
    fn in_list(&self, id: u32) -> bool {
        let mut parent = self.state.instances[id as usize].parent;
        while let Some(p) = parent {
            let ancestor = &self.state.instances[p as usize];
            match ancestor.kind {
                15 | 16 | 19 | 28 => parent = ancestor.parent,
                kind => return matches!(kind, 13 | 33),
            }
        }
        false
    }

    pub(super) fn row(
        &mut self,
        node: Node,
        items: Value,
        index: u32,
        scope: &mut Vec<Value>,
    ) -> Result<Value> {
        self.budget.charge(1)?;
        let ordinal = Value::Int(i64::from(index));
        let item = if let Value::List(range) = items {
            *self
                .values()
                .list(range)?
                .get(index as usize)
                .ok_or(Error::InvalidReference)?
        } else {
            ordinal
        };
        scope.resize(node.locals as usize, Value::Null);
        scope.extend_from_slice(&[item, ordinal]);
        let props = node
            .properties
            .slice(&self.doc.tree.properties)
            .ok_or(Error::InvalidReference)?;
        match props.iter().find(|p| p.key == 40).map(|p| p.value) {
            Some(PropertyValue::Expression(expr)) => self.eval(expr, scope),
            Some(PropertyValue::Constant(value)) => Ok(value),
            _ => Ok(item),
        }
    }

    pub(super) fn build_rows(
        &mut self,
        id: u32,
        node: Node,
        mut items: Value,
        mut scope: Vec<Value>,
        depth: usize,
    ) -> Result<()> {
        if matches!(items, Value::Record(_)) {
            self.budget
                .charge(crate::builtins::cost(self.values(), 111, &[items])?)?;
            items = crate::builtin_table::call(
                &self.doc.constants,
                &mut self.state.arena,
                111,
                &[items],
            )?;
        }
        let count = match items {
            Value::List(range) => range.count,
            other => self.values().integer(other).unwrap_or(0).clamp(0, 100_000) as u32,
        };
        let instance = &self.state.instances[id as usize];
        let index = instance.node;
        let window = if self.in_list(id) {
            let key = instance.identity;
            let requested = self.windows.remove(&key).unwrap_or_default();
            let window = requested.clamp(count);
            self.state.lists.insert(
                key,
                List {
                    count,
                    window: window.clone(),
                    instance: id,
                    items,
                },
            );
            window
        } else {
            Window {
                range: 0..count,
                retained: Vec::new(),
            }
        };
        let children = node
            .children
            .slice(&self.doc.tree.children)
            .ok_or(Error::InvalidReference)?;
        for i in window.indices() {
            self.state.reads.clear();
            let key = self.row(node, items, i, &mut scope)?;
            self.state.dependencies.require_rebuild(&self.state.reads);
            let row = self.add(index, 19, Some(id), &scope, Some((i, key)))?;
            for &child in children {
                self.build(child, Some(row), &scope, depth + 1)?;
            }
        }
        Ok(())
    }
}

impl Session<'_> {
    pub fn lazy_rows(&self, id: InstanceId) -> Option<(u32, Range<u32>)> {
        self.frame
            .lists
            .get(&id)
            .map(|l| (l.count, l.window.range.clone()))
    }

    pub fn retained_rows(&self, id: InstanceId) -> Option<&[u32]> {
        self.frame
            .lists
            .get(&id)
            .map(|l| l.window.retained.as_slice())
    }

    pub fn with_row_keys<R>(
        &mut self,
        id: InstanceId,
        range: Range<u32>,
        visit: impl FnOnce(Values<'_>, &[Value]) -> R,
    ) -> Result<R> {
        let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
        if range.start > range.end || range.end > list.count {
            return Err(Error::InvalidReference);
        }
        let items = list.items;
        let instance = &self.frame.instances[list.instance as usize];
        let node = *self
            .document
            .tree
            .node(instance.node)
            .ok_or(Error::InvalidReference)?;
        let mut scope = instance
            .locals
            .slice(&self.frame.locals)
            .ok_or(Error::InvalidReference)?
            .to_vec();
        let mark = self.frame.arena.mark();
        let result = self.with_turn(|turn| {
            let mut keys = Vec::with_capacity(range.len());
            for i in range {
                turn.state.reads.clear();
                keys.push(turn.row(node, items, i, &mut scope)?);
            }
            Ok(visit(turn.values(), &keys))
        });
        self.frame.arena.rewind(mark);
        result
    }

    pub(super) fn with_turn<R>(
        &mut self,
        work: impl FnOnce(&mut Turn<'_, '_>) -> Result<R>,
    ) -> Result<R> {
        let mut turn = Turn {
            ids: Identities::new(1),
            windows: HashMap::new(),
            animation_ms: 0,
            action_steps: 0,
            exclusive: None,
            target: None,
            doc: &self.document,
            hosts: &self.hosts,
            trust: self.trust,
            state: &mut self.frame,
            budget: Budget::frame(),
        };
        work(&mut turn)
    }
}

impl Session<'_> {
    pub(super) fn update_windows(&mut self, events: &[Event<'_>]) -> Result<()> {
        let revision = self
            .revision
            .checked_add(1)
            .ok_or(Error::Limit("revision"))?;
        let mut windows: HashMap<_, _> = self
            .frame
            .lists
            .iter()
            .map(|(&id, l)| (id, l.window.clone()))
            .collect();
        let mut budget = Budget::frame();
        for event in events {
            let (id, range, retained) = match event {
                Event::Rows(id, range) => (*id, range, &[][..]),
                Event::RowsWith(id, range, retained) => (*id, range, *retained),
                _ => return Err(Error::InvalidReference),
            };
            budget.charge(1 + retained.len())?;
            let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
            windows.insert(id, Window::checked(list.count, range.clone(), retained)?);
        }
        let ids = Identities::resume(self.next_identity, self.instances(), self.values())?;
        let mark = self.frame.arena.mark();
        let mut next = FrameState {
            slots: std::mem::take(&mut self.frame.slots),
            arena: std::mem::take(&mut self.frame.arena),
            stack: std::mem::take(&mut self.frame.stack),
            reads: std::mem::take(&mut self.frame.reads),
            instances: Vec::with_capacity(self.frame.instances.len()),
            properties: Vec::with_capacity(self.frame.properties.len()),
            locals: Vec::with_capacity(self.frame.locals.len()),
            ..Default::default()
        };
        let mut turn = Turn {
            ids,
            windows,
            budget,
            animation_ms: 0,
            action_steps: 0,
            exclusive: None,
            target: None,
            doc: &self.document,
            hosts: &self.hosts,
            trust: self.trust,
            state: &mut next,
        };
        if let Err(error) = turn
            .build(self.document.root, None, &[], 0)
            .and_then(|_| turn.budget.check_time())
        {
            next.arena.rewind(mark);
            self.frame.slots = next.slots;
            self.frame.arena = next.arena;
            self.frame.stack = next.stack;
            self.frame.reads = next.reads;
            return Err(error);
        }
        self.next_identity = turn.ids.next();
        if self.projecting {
            next.animation_ms = self.frame.animation_ms;
            next.effects = std::mem::take(&mut self.frame.effects);
        }
        next.usage = std::mem::take(&mut self.frame.usage);
        next.pending = std::mem::take(&mut self.frame.pending);
        next.timers = std::mem::take(&mut self.frame.timers);
        next.subscriptions = std::mem::take(&mut self.frame.subscriptions);
        self.frame = next;
        self.revision = revision;
        Ok(())
    }
}
