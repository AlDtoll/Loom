use super::Input;

const MAX_VALUES: usize = 2_000_000 - 2;

enum Values<'a> {
    List(Vec<Input<'a>>),
    Record(Vec<(&'a str, Input<'a>)>),
}

struct Group<'a> {
    parent: usize,
    index: usize,
    values: Values<'a>,
}

impl Group<'_> {
    fn input(&self) -> Input<'_> {
        match &self.values {
            Values::List(items) => Input::List(items),
            Values::Record(fields) => Input::Record(fields),
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    levels: Vec<Vec<Group<'a>>>,
    left: usize,
    recording: bool,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (item, rest) = self.data.split_at_checked(n)?;
        self.data = rest;
        Some(item)
    }

    fn count(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }

    fn text(&mut self) -> Option<&'a str> {
        let n = self.count()?;
        (n <= crate::values::STRING_BYTES || self.recording).then_some(())?;
        std::str::from_utf8(self.take(n)?).ok()
    }

    fn node(&mut self, level: usize, parent: usize, index: usize) -> Option<Input<'a>> {
        if level > 64 || level == 64 && !self.recording {
            return None;
        }
        let tag = self.take(1)?[0];
        Some(match tag {
            0 => Input::Null,
            1 | 2 => Input::Bool(tag == 2),
            3 => Input::Int(i64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            4 => Input::Double(f64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            5 => Input::Text(self.text()?),
            6 | 7 => {
                let n = self.count()?;
                self.left = self.left.checked_sub(n)?;
                let minimum = if tag == 6 { 1 } else { 5 };
                if n > self.data.len() / minimum {
                    return None;
                }
                if self.levels.len() == level {
                    self.levels.push(Vec::new());
                }
                let id = self.levels[level].len();
                let values = if tag == 6 {
                    let mut items = Vec::with_capacity(n);
                    for i in 0..n {
                        items.push(self.node(level + 1, id, i)?);
                    }
                    Values::List(items)
                } else {
                    let mut fields = Vec::with_capacity(n);
                    for i in 0..n {
                        if self.recording && self.take(1)? != [5] {
                            return None;
                        }
                        fields.push((self.text()?, self.node(level + 1, id, i)?));
                    }
                    Values::Record(fields)
                };
                self.levels[level].push(Group {
                    parent,
                    index,
                    values,
                });
                Input::Null
            }
            _ => return None,
        })
    }
}

fn visit<T>(
    mut levels: Vec<Vec<Group<'_>>>,
    children: &[Group<'_>],
    work: impl FnOnce(Input<'_>) -> T,
) -> T {
    let Some(mut groups) = levels.pop() else {
        return work(children[0].input());
    };
    for child in children {
        let target = match &mut groups[child.parent].values {
            Values::List(items) => &mut items[child.index],
            Values::Record(fields) => &mut fields[child.index].1,
        };
        *target = child.input();
    }
    visit(levels, &groups, work)
}

impl Reader<'_> {
    fn read<T>(mut self, work: impl FnOnce(Input<'_>) -> T) -> Option<T> {
        let root = self.node(0, 0, 0)?;
        if !self.recording && !self.data.is_empty() {
            return None;
        }
        Some(if self.levels.is_empty() {
            work(root)
        } else {
            visit(self.levels, &[], work)
        })
    }
}

pub fn page<T>(bytes: &[u8], work: impl FnOnce(Input<'_>) -> T) -> Option<T> {
    if bytes.len() > 16 << 20 {
        return None;
    }
    Reader {
        data: bytes.strip_prefix(b"LPI1")?,
        levels: Vec::new(),
        left: MAX_VALUES,
        recording: false,
    }
    .read(work)
}

pub fn recorded<T>(bytes: &[u8], work: impl FnOnce(Input<'_>) -> T) -> Option<T> {
    Reader {
        data: bytes,
        levels: Vec::new(),
        left: MAX_VALUES,
        recording: true,
    }
    .read(work)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighboring_groups_keep_their_own_children() {
        let mut data = b"LPI1".to_vec();
        data.extend([6, 3, 0, 0, 0, 7, 2, 0, 0, 0, 1, 0, 0, 0, b'a', 0]);
        data.extend([1, 0, 0, 0, b'b', 6, 1, 0, 0, 0, 2, 6, 0, 0, 0, 0]);
        data.extend([6, 2, 0, 0, 0, 1, 7, 0, 0, 0, 0]);
        page(&data, |root| {
            let Input::List([Input::Record(first), Input::List([]), Input::List(last)]) = root
            else {
                panic!();
            };
            assert!(matches!(
                first,
                [("a", Input::Null), ("b", Input::List([Input::Bool(true)]))]
            ));
            assert!(matches!(last, [Input::Bool(false), Input::Record([])]));
        })
        .unwrap();
        for n in 0..data.len() {
            assert!(page(&data[..n], |_| ()).is_none());
        }
        data.push(0);
        assert!(page(&data, |_| ()).is_none());
    }

    #[test]
    fn recorded_keys_have_a_tag_and_the_expected_state_follows_the_argument() {
        let data = [7, 1, 0, 0, 0, 5, 1, 0, 0, 0, b'x', 2, 0];
        assert_eq!(
            recorded(&data, |v| matches!(
                v,
                Input::Record([("x", Input::Bool(true))])
            )),
            Some(true)
        );
        assert_eq!(recorded(&data[..11], |_| ()), None);
    }

    #[test]
    fn sizes_and_depth_are_checked_before_visiting() {
        let mut data = b"LPI1".to_vec();
        data.push(6);
        data.extend((MAX_VALUES as u32 + 1).to_le_bytes());
        data.resize(data.len() + MAX_VALUES + 1, 0);
        assert!(page(&data, |_| ()).is_none());
        let mut deep = b"LPI1".to_vec();
        for _ in 0..64 {
            deep.extend([6, 1, 0, 0, 0]);
        }
        deep.push(0);
        assert!(page(&deep, |_| ()).is_none());
    }
}
