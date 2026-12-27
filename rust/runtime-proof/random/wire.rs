use loom_runtime::session::Input;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    Text(String),
    List(Vec<Val>),
    Record(Vec<(String, Val)>),
    Spans,
}

impl Val {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            Self::Double(n) if n.is_finite() => Some(*n as i64),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Double(n) => Some(*n),
            Self::Int(n) => Some(*n as f64),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Val]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_record(&self) -> Option<&[(String, Val)]> {
        match self {
            Self::Record(fields) => Some(fields),
            _ => None,
        }
    }

    pub fn field(&self, name: &str) -> Option<&Val> {
        self.as_record()?
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v)
    }

    pub fn has_spans(&self) -> bool {
        match self {
            Self::Spans => true,
            Self::List(items) => items.iter().any(Self::has_spans),
            Self::Record(fields) => fields.iter().any(|(_, v)| v.has_spans()),
            _ => false,
        }
    }

    pub fn strip_spans(&self) -> Val {
        match self {
            Self::Spans => Val::Null,
            Self::List(items) => Val::List(items.iter().map(Self::strip_spans).collect()),
            Self::Record(fields) => Val::Record(
                fields
                    .iter()
                    .map(|(k, v)| (k.clone(), v.strip_spans()))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}

pub fn decode_core(mut bytes: &[u8]) -> Result<(Val, &[u8]), String> {
    fn read<'a>(bytes: &mut &'a [u8], depth: usize) -> Result<Val, String> {
        if depth > 64 {
            return Err("core value depth".into());
        }
        let (&tag, rest) = bytes.split_first().ok_or("short core value")?;
        *bytes = rest;
        let take = |b: &mut &'a [u8], n: usize| -> Result<&'a [u8], String> {
            let (head, tail) = b.split_at_checked(n).ok_or("short core payload")?;
            *b = tail;
            Ok(head)
        };
        let count = |b: &mut &'a [u8]| -> Result<usize, String> {
            Ok(u32::from_le_bytes(take(b, 4)?.try_into().unwrap()) as usize)
        };
        match tag {
            0 => Ok(Val::Null),
            1 => Ok(Val::Bool(false)),
            2 => Ok(Val::Bool(true)),
            3 => Ok(Val::Int(i64::from_le_bytes(take(bytes, 8)?.try_into().unwrap()))),
            4 => Ok(Val::Double(f64::from_le_bytes(
                take(bytes, 8)?.try_into().unwrap(),
            ))),
            5 => {
                let n = count(bytes)?;
                let text = std::str::from_utf8(take(bytes, n)?).map_err(|_| "bad utf8")?;
                Ok(Val::Text(text.to_owned()))
            }
            6 => {
                let n = count(bytes)?;
                if n > 2_000_000 {
                    return Err("list too large".into());
                }
                let mut items = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    items.push(read(bytes, depth + 1)?);
                }
                Ok(Val::List(items))
            }
            7 => {
                let n = count(bytes)?;
                if n > 2_000_000 {
                    return Err("record too large".into());
                }
                let mut fields = Vec::with_capacity(n.min(64));
                for _ in 0..n {
                    if take(bytes, 1)? != [5] {
                        return Err("record key tag".into());
                    }
                    let klen = count(bytes)?;
                    let key = std::str::from_utf8(take(bytes, klen)?)
                        .map_err(|_| "bad key utf8")?
                        .to_owned();
                    let val = read(bytes, depth + 1)?;
                    fields.push((key, val));
                }
                Ok(Val::Record(fields))
            }
            8 => {
                let _ = read(bytes, depth + 1)?;
                Ok(Val::Spans)
            }
            _ => Err(format!("unknown core tag {tag}")),
        }
    }
    let val = read(&mut bytes, 0)?;
    Ok((val, bytes))
}

pub fn decode_packets(mut bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        let (len_bytes, rest) = bytes.split_at_checked(4).ok_or("short packet len")?;
        let n = u32::from_le_bytes(len_bytes.try_into().unwrap()) as usize;
        if n > (256 << 20) {
            return Err("packet too large".into());
        }
        let (payload, tail) = rest.split_at_checked(n).ok_or("short packet payload")?;
        out.push(payload.to_vec());
        bytes = tail;
    }
    Ok(out)
}

pub fn with_inputs<T>(vals: &[Val], work: impl FnOnce(&[Input<'_>]) -> T) -> T {
    enum Flat<'a> {
        Scalar(Input<'a>),
        List(Vec<usize>),
        Record(Vec<(&'a str, usize)>),
    }

    struct Node<'a> {
        flat: Flat<'a>,
        level: usize,
    }

    fn flatten<'a>(val: &'a Val, nodes: &mut Vec<Node<'a>>) -> usize {
        let (flat, level) = match val {
            Val::Null | Val::Spans => (Flat::Scalar(Input::Null), 0),
            Val::Bool(b) => (Flat::Scalar(Input::Bool(*b)), 0),
            Val::Int(n) => (Flat::Scalar(Input::Int(*n)), 0),
            Val::Double(n) => (Flat::Scalar(Input::Double(*n)), 0),
            Val::Text(s) => (Flat::Scalar(Input::Text(s.as_str())), 0),
            Val::List(items) => {
                let mut ids = Vec::with_capacity(items.len());
                let mut level = 0;
                for item in items {
                    let id = flatten(item, nodes);
                    level = level.max(nodes[id].level + 1);
                    ids.push(id);
                }
                (Flat::List(ids), level)
            }
            Val::Record(fields) => {
                let mut pairs = Vec::with_capacity(fields.len());
                let mut level = 0;
                for (k, v) in fields {
                    let id = flatten(v, nodes);
                    level = level.max(nodes[id].level + 1);
                    pairs.push((k.as_str(), id));
                }
                (Flat::Record(pairs), level)
            }
        };
        nodes.push(Node { flat, level });
        nodes.len() - 1
    }

    fn build<T>(
        nodes: &[Node<'_>],
        roots: &[usize],
        level: usize,
        previous: Vec<Input<'_>>,
        work: &mut impl FnMut(&[Input<'_>]) -> T,
    ) -> T {
        let mut lists = Vec::new();
        let mut records = Vec::new();
        for node in nodes.iter().filter(|n| n.level == level) {
            match &node.flat {
                Flat::List(ids) => {
                    lists.push(ids.iter().map(|&i| previous[i]).collect::<Vec<_>>());
                }
                Flat::Record(pairs) => {
                    records.push(
                        pairs
                            .iter()
                            .map(|&(k, i)| (k, previous[i]))
                            .collect::<Vec<_>>(),
                    );
                }
                Flat::Scalar(_) => {}
            }
        }
        let mut current = previous;
        let mut list_iter = lists.iter();
        let mut rec_iter = records.iter();
        for (i, node) in nodes.iter().enumerate().filter(|(_, n)| n.level == level) {
            current[i] = match node.flat {
                Flat::Scalar(v) => v,
                Flat::List(_) => Input::List(list_iter.next().unwrap()),
                Flat::Record(_) => Input::Record(rec_iter.next().unwrap()),
            };
        }
        if nodes.iter().any(|n| n.level > level) {
            build(nodes, roots, level + 1, current, work)
        } else {
            let result: Vec<Input<'_>> = roots.iter().map(|&r| current[r]).collect();
            work(&result)
        }
    }

    let mut nodes = Vec::new();
    let roots: Vec<usize> = vals.iter().map(|v| flatten(v, &mut nodes)).collect();
    let blank = vec![Input::Null; nodes.len()];
    let mut work = Some(work);
    build(&nodes, &roots, 0, blank, &mut |inputs| {
        work.take().unwrap()(inputs)
    })
}

pub fn val_from_runtime(values: loom_runtime::values::Values<'_>, value: loom_runtime::model::Value, depth: usize) -> Option<Val> {
    if depth > 24 {
        return None;
    }
    use loom_runtime::model::Value;
    match value {
        Value::Null => Some(Val::Null),
        Value::Bool(b) => Some(Val::Bool(b)),
        Value::Int(n) => Some(Val::Int(n)),
        Value::Double(n) => Some(Val::Double(n)),
        Value::String(id) => Some(Val::Text(values.string(id).ok()?.to_owned())),
        Value::List(range) => {
            let items = values.list(range).ok()?;
            let mut out = Vec::with_capacity(items.len().min(512));
            for &item in items.iter().take(512) {
                out.push(val_from_runtime(values, item, depth + 1)?);
            }
            Some(Val::List(out))
        }
        Value::Record(id) => {
            let (keys, items) = values.record(id).ok()?;
            let mut fields = Vec::with_capacity(keys.len());
            for (&k, &v) in keys.iter().zip(items) {
                fields.push((
                    values.string(k).ok()?.to_owned(),
                    val_from_runtime(values, v, depth + 1)?,
                ));
            }
            Some(Val::Record(fields))
        }
        Value::Spans(_) => Some(Val::Spans),
    }
}

pub fn parse_json(text: &str) -> Result<Val, String> {
    struct Parser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> Parser<'a> {
        fn skip(&mut self) {
            while let Some(&b) = self.bytes.get(self.pos) {
                if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }

        fn peek(&mut self) -> Option<u8> {
            self.skip();
            self.bytes.get(self.pos).copied()
        }

        fn parse_str(&mut self) -> Result<String, String> {
            self.skip();
            if self.bytes.get(self.pos) != Some(&b'"') {
                return Err("expected quote".into());
            }
            self.pos += 1;
            let mut out = String::new();
            while let Some(&b) = self.bytes.get(self.pos) {
                self.pos += 1;
                if b == b'"' {
                    return Ok(out);
                }
                if b == b'\\' {
                    let esc = *self.bytes.get(self.pos).ok_or("eof escape")?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\x08'),
                        b'f' => out.push('\x0c'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = std::str::from_utf8(
                                self.bytes.get(self.pos..self.pos + 4).ok_or("short unicode")?,
                            )
                            .map_err(|_| "bad unicode")?;
                            self.pos += 4;
                            let code = u16::from_str_radix(hex, 16).map_err(|_| "hex")?;
                            if (0xD800..=0xDBFF).contains(&code)
                                && self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u")
                            {
                                let lo_hex = std::str::from_utf8(
                                    self.bytes
                                        .get(self.pos + 2..self.pos + 6)
                                        .ok_or("short surrogate")?,
                                )
                                .map_err(|_| "bad surrogate")?;
                                let lo = u16::from_str_radix(lo_hex, 16).map_err(|_| "hex")?;
                                if (0xDC00..=0xDFFF).contains(&lo) {
                                    self.pos += 6;
                                    let combined = 0x10000
                                        + (((code as u32 - 0xD800) << 10) | (lo as u32 - 0xDC00));
                                    if let Some(ch) = char::from_u32(combined) {
                                        out.push(ch);
                                        continue;
                                    }
                                }
                            }
                            out.push(char::from_u32(code as u32).unwrap_or('\u{FFFD}'));
                        }
                        other => out.push(other as char),
                    }
                } else if b < 0x80 {
                    out.push(b as char);
                } else {
                    let start = self.pos - 1;
                    while self.bytes.get(self.pos).is_some_and(|&c| (c & 0xC0) == 0x80) {
                        self.pos += 1;
                    }
                    let slice = std::str::from_utf8(&self.bytes[start..self.pos])
                        .map_err(|_| "utf8")?;
                    out.push_str(slice);
                }
            }
            Err("unterminated string".into())
        }

        fn parse_val(&mut self, depth: usize) -> Result<Val, String> {
            if depth > 64 {
                return Err("json depth".into());
            }
            match self.peek().ok_or("json eof")? {
                b'n' => {
                    if self.bytes.get(self.pos..self.pos + 4) == Some(b"null") {
                        self.pos += 4;
                        Ok(Val::Null)
                    } else {
                        Err("expected null".into())
                    }
                }
                b't' => {
                    if self.bytes.get(self.pos..self.pos + 4) == Some(b"true") {
                        self.pos += 4;
                        Ok(Val::Bool(true))
                    } else {
                        Err("expected true".into())
                    }
                }
                b'f' => {
                    if self.bytes.get(self.pos..self.pos + 5) == Some(b"false") {
                        self.pos += 5;
                        Ok(Val::Bool(false))
                    } else {
                        Err("expected false".into())
                    }
                }
                b'"' => Ok(Val::Text(self.parse_str()?)),
                b'[' => {
                    self.pos += 1;
                    let mut items = Vec::new();
                    if self.peek() == Some(b']') {
                        self.pos += 1;
                        return Ok(Val::List(items));
                    }
                    loop {
                        items.push(self.parse_val(depth + 1)?);
                        match self.peek() {
                            Some(b',') => self.pos += 1,
                            Some(b']') => {
                                self.pos += 1;
                                return Ok(Val::List(items));
                            }
                            _ => return Err("expected comma or ]".into()),
                        }
                    }
                }
                b'{' => {
                    self.pos += 1;
                    let mut map = BTreeMap::new();
                    if self.peek() == Some(b'}') {
                        self.pos += 1;
                        return Ok(Val::Record(Vec::new()));
                    }
                    loop {
                        let key = self.parse_str()?;
                        if self.peek() != Some(b':') {
                            return Err("expected :".into());
                        }
                        self.pos += 1;
                        let val = self.parse_val(depth + 1)?;
                        map.insert(key, val);
                        match self.peek() {
                            Some(b',') => self.pos += 1,
                            Some(b'}') => {
                                self.pos += 1;
                                return Ok(Val::Record(map.into_iter().collect()));
                            }
                            _ => return Err("expected comma or }".into()),
                        }
                    }
                }
                _ => {
                    let start = self.pos;
                    while let Some(&b) = self.bytes.get(self.pos) {
                        if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E') {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                    let slice = std::str::from_utf8(&self.bytes[start..self.pos])
                        .map_err(|_| "bad number")?;
                    if !slice.contains(['.', 'e', 'E'])
                        && let Ok(n) = slice.parse::<i64>()
                    {
                        return Ok(Val::Int(n));
                    }
                    let n = slice.parse::<f64>().map_err(|_| format!("bad num {slice}"))?;
                    Ok(Val::Double(n))
                }
            }
        }
    }

    let mut parser = Parser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    parser.parse_val(0)
}
