use super::*;

const SECTION: u16 = 198;
const STICKY: u16 = 136;
const CONDITION: u16 = 38;
const ROW_HEIGHT: u16 = 290;
const TEMPLATE_DEPTH: usize = 128;

#[derive(Debug, Default, PartialEq)]
pub struct RowFacts {
    pub keys: Vec<u64>,
    pub sections: Vec<usize>,
    pub heights: Vec<f64>,
    pub sticky: Vec<usize>,
    pub sticky_nodes: Vec<u32>,
    pub fixed: bool,
}

fn property(doc: &Document<'_>, node: &Node, key: u16) -> Option<PropertyValue> {
    let props = node.properties.slice(&doc.tree.properties)?;
    props.iter().rev().find(|p| p.key == key).map(|p| p.value)
}

fn has_header(doc: &Document<'_>, id: NodeId, depth: usize) -> Result<bool> {
    if depth > TEMPLATE_DEPTH {
        return Err(Error::Limit("element depth"));
    }
    let node = doc.tree.node(id).ok_or(Error::InvalidReference)?;
    if !matches!(node.kind, 15 | 19 | 28) {
        return Ok([SECTION, STICKY]
            .iter()
            .any(|&key| property(doc, node, key).is_some()));
    }
    let children = node
        .children
        .slice(&doc.tree.children)
        .ok_or(Error::InvalidReference)?;
    for &child in children {
        if has_header(doc, child, depth + 1)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn sticky_nodes(
    doc: &Document<'_>,
    values: Values<'_>,
    id: NodeId,
    nodes: &mut Vec<u32>,
    depth: usize,
) -> Result<bool> {
    if depth > TEMPLATE_DEPTH {
        return Err(Error::Limit("element depth"));
    }
    let node = doc.tree.node(id).ok_or(Error::InvalidReference)?;
    if !matches!(node.kind, 15 | 19 | 28) {
        let found = property(doc, node, STICKY);
        if let Some(value) = found {
            let never = matches!(value, PropertyValue::Constant(v) if !values.truth(v)?);
            if !never {
                nodes.push(id.0);
            }
        }
        return Ok(found.is_some());
    }
    let children = node
        .children
        .slice(&doc.tree.children)
        .ok_or(Error::InvalidReference)?;
    let mut found = false;
    for &child in children {
        found |= sticky_nodes(doc, values, child, nodes, depth + 1)?;
    }
    Ok(found)
}

impl Turn<'_, '_> {
    fn resolved(&mut self, value: PropertyValue, scope: &[Value]) -> Result<Value> {
        match value {
            PropertyValue::Constant(value) => Ok(value),
            PropertyValue::Expression(expr) => self.eval(expr, scope),
            PropertyValue::Binding(slot) => self
                .state
                .slots
                .get(slot.0 as usize)
                .copied()
                .ok_or(Error::InvalidReference),
            PropertyValue::Action(_) => Ok(Value::Null),
        }
    }

    fn header(
        &mut self,
        id: NodeId,
        key: u16,
        scope: &mut Vec<Value>,
        depth: usize,
    ) -> Result<Option<Value>> {
        self.budget.charge(1)?;
        if !has_header(self.doc, id, depth)? {
            return Ok(None);
        }
        let node = *self.doc.tree.node(id).ok_or(Error::InvalidReference)?;
        let doc = self.doc;
        let children = node
            .children
            .slice(&doc.tree.children)
            .ok_or(Error::InvalidReference)?;
        let base = scope.len();
        let found = match node.kind {
            15 => {
                let condition = property(doc, &node, CONDITION).ok_or(Error::InvalidReference)?;
                let value = self.resolved(condition, scope)?;
                let branch = usize::from(!self.values().truth(value)?);
                match children.get(branch) {
                    Some(&child) => self.header(child, key, scope, depth + 1)?,
                    None => None,
                }
            }
            19 | 28 => {
                if node.kind == 28 {
                    scope.resize(node.locals as usize, Value::Null);
                    let props = node
                        .properties
                        .slice(&doc.tree.properties)
                        .ok_or(Error::InvalidReference)?;
                    for prop in props {
                        let value = self.resolved(prop.value, scope)?;
                        scope.push(value);
                    }
                }
                let mut found = None;
                for &child in children {
                    found = self.header(child, key, scope, depth + 1)?;
                    if found.is_some() {
                        break;
                    }
                }
                found
            }
            _ => match property(doc, &node, key) {
                Some(value) => Some(self.resolved(value, scope)?),
                None => None,
            },
        };
        scope.resize(base, Value::Null);
        Ok(found)
    }
}

impl Turn<'_, '_> {
    fn first_header(&mut self, children: &[NodeId], key: u16, scope: &mut Vec<Value>) -> Result<Option<Value>> {
        for &child in children {
            if let Some(value) = self.header(child, key, scope, 0)? {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }
}

impl Session<'_> {
    pub fn row_facts(&mut self, id: InstanceId) -> Result<RowFacts> {
        let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
        let (count, items) = (list.count, list.items);
        let instance = &self.frame.instances[list.instance as usize];
        let node = *self
            .document
            .tree
            .node(instance.node)
            .ok_or(Error::InvalidReference)?;
        let height = property(&self.document, &node, ROW_HEIGHT);
        let children = node
            .children
            .slice(&self.document.tree.children)
            .ok_or(Error::InvalidReference)?
            .to_vec();
        let mut headed = false;
        let mut facts = RowFacts::default();
        let mut sticks = false;
        for &child in &children {
            headed |= has_header(&self.document, child, 0)?;
            sticks |= sticky_nodes(&self.document, self.values(), child, &mut facts.sticky_nodes, 0)?;
        }
        let mut scope = instance
            .locals
            .slice(&self.frame.locals)
            .ok_or(Error::InvalidReference)?
            .to_vec();
        let mark = self.frame.arena.mark();
        let result = self.with_turn(|turn| {
            for index in 0..count {
                turn.state.reads.clear();
                let key = turn.row(node, items, index, &mut scope)?;
                facts.keys.push(crate::layout::page::fingerprint(turn.values(), key)?);
                if let Some(height) = height {
                    let value = turn.resolved(height, &scope)?;
                    let height = turn.values().double(value).unwrap_or(0.0);
                    let known = (0.0..=i32::MAX as f64).contains(&height);
                    facts.heights.push(if known { height } else { 0.0 });
                }
                if !headed {
                    continue;
                }
                if sticks && let Some(value) = turn.first_header(&children, STICKY, &mut scope)?
                    && turn.values().truth(value)?
                {
                    facts.fixed |= matches!(value, Value::String(id) if turn.values().string(id)? == "fixed");
                    facts.sticky.push(index as usize);
                    facts.sections.push(index as usize);
                    continue;
                }
                if let Some(value) = turn.first_header(&children, SECTION, &mut scope)?
                    && turn.values().truth(value)?
                {
                    facts.sections.push(index as usize);
                }
            }
            Ok(())
        });
        self.frame.arena.rewind(mark);
        result.map(|()| facts)
    }
}
