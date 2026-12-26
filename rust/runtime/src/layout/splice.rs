use super::page::PageLayout;
use super::tree::{Kind, NIL};
use crate::session::{Rearranged, Session};
use crate::values::{Error, Result};
use std::ops::Range;

pub(super) struct Joined {
    pub fresh: Vec<Range<usize>>,
    lists: Vec<u32>,
}

impl PageLayout {
    pub(super) fn rearranged<'s>(&self, session: &'s Session<'_>) -> Option<&'s Rearranged> {
        let next = !self.is_all_dirty() && self.revision() + 1 == session.revision();
        let known = session.rearranged().filter(|_| next && !self.has_relearned())?;
        (known.before as usize == self.elements.len()).then_some(known)
    }

    pub(super) fn follow(&mut self, session: &Session<'_>, news: &Rearranged) -> Result<Joined> {
        let instances = session.instances();
        let old = std::mem::take(&mut self.elements);
        self.elements.reserve_exact(instances.len());
        self.removed.clear();
        let mut fresh = Vec::new();
        let mut from = 0;
        for range in &news.order {
            let (start, end) = (range.start as usize, range.end as usize);
            let at = self.elements.len();
            if start < old.len() {
                self.removed.extend_from_slice(&old[from..start]);
                from = end;
                self.elements.extend_from_slice(&old[start..end]);
                if at != start {
                    for (index, &e) in (at as u32..).zip(&old[start..end]) {
                        self.bound[e as usize].instance = index;
                    }
                }
                continue;
            }
            let built = at..at + end - start;
            let new = instances.get(built.clone()).ok_or(Error::InvalidReference)?;
            for (index, instance) in (at as u32..).zip(new) {
                let e = self.create(instance);
                self.bound[e as usize].instance = index;
                self.elements.push(e);
            }
            fresh.push(built);
        }
        self.removed.extend_from_slice(&old[from..]);
        for &e in &self.removed {
            let bound = &mut self.bound[e as usize];
            bound.instance = u32::MAX;
            self.by_identity.remove(&bound.identity);
        }
        let lists = news.lists.iter().filter_map(|&id| self.live(id)).collect();
        Ok(Joined { fresh, lists })
    }

    pub(super) fn join(&mut self, session: &Session<'_>, joined: Joined) -> Result<()> {
        let instances = session.instances();
        let known = self.lists.len();
        let mut fresh = joined.fresh.into_iter().peekable();
        for list in joined.lists {
            let index = self.instance_of(list);
            while let Some(range) = fresh.next_if(|range| range.start < index as usize) {
                self.connect(session, range)?;
            }
            self.children.clear();
            let below = instances.iter().zip(&self.elements).skip(index as usize + 1);
            let below = below.take_while(|(i, _)| i.parent.is_some_and(|p| p >= index));
            let rows = below.filter(|(i, _)| i.parent == Some(index));
            self.children.extend(rows.map(|(_, &e)| e));
            self.adopt_children(list);
            if let Some((count, _)) = session.lazy_rows(self.identity(list)) {
                self.fill_rows(session, index as usize, count as usize)?;
            }
        }
        for range in fresh {
            self.connect(session, range)?;
        }
        let bound = &self.bound;
        let lists = self.lists.len();
        if !self.removed.is_empty() {
            self.lists.retain(|&e| bound[e as usize].instance != u32::MAX);
        }
        if lists != known {
            self.lists.sort_unstable_by_key(|&e| bound[e as usize].instance);
        }
        Ok(())
    }

    pub(super) fn connect(&mut self, session: &Session<'_>, range: Range<usize>) -> Result<()> {
        let instances = &session.instances()[range.clone()];
        let start = range.start;
        for list in [&mut self.first_child, &mut self.last_child, &mut self.next_sibling] {
            list.clear();
            list.resize(range.len(), NIL);
        }
        for (at, instance) in instances.iter().enumerate() {
            let Some(parent) = instance.parent else {
                self.root = self.elements[start + at];
                continue;
            };
            let Some(parent) = (parent as usize).checked_sub(start) else {
                continue;
            };
            match self.last_child[parent] {
                NIL => self.first_child[parent] = at as u32,
                before => self.next_sibling[before as usize] = at as u32,
            }
            self.last_child[parent] = at as u32;
        }
        for (at, instance) in instances.iter().enumerate() {
            self.children.clear();
            let mut child = self.first_child[at];
            while child != NIL {
                self.children.push(self.elements[start + child as usize]);
                child = self.next_sibling[child as usize];
            }
            self.adopt_children(self.elements[start + at]);
            if instance.kind == Kind::ForEach as u8
                && let Some((count, _)) = session.lazy_rows(instance.identity)
            {
                self.lists.push(self.elements[start + at]);
                self.fill_rows(session, start + at, count as usize)?;
            }
        }
        Ok(())
    }
}
