#![forbid(unsafe_code)]
#[allow(dead_code)]
#[path = "page_layout.rs"]
mod page_layout;
#[allow(dead_code)]
#[path = "../../runtime-proof/session.rs"]
mod proof;

use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::page::PageLayout;
use loom_runtime::session::Session;
use std::collections::BTreeMap;
use std::io::Read;

#[derive(Default, Debug, PartialEq)]
struct Row {
    kind: String,
    node: String,
    frame: String,
    scroll: String,
}

type Rows = BTreeMap<String, Row>;

fn bits(v: f64) -> String {
    format!("d{:016x}", v.to_bits())
}

fn numbers(values: &[f64]) -> String {
    let all: Vec<String> = values.iter().map(|&v| bits(v)).collect();
    format!("[{}]", all.join(","))
}

fn number(text: &str) -> f64 {
    u64::from_str_radix(text.trim_start_matches('d'), 16).map_or(0.0, f64::from_bits)
}

fn shown(list: &str) -> String {
    let all: Vec<String> =
        list.trim_matches(['[', ']']).split(',').map(|n| number(n).to_string()).collect();
    all.join(" ")
}

fn transcript(text: &str) -> Vec<Rows> {
    let mut steps: Vec<Rows> = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let [step, path, property, payload] = fields[..] else { continue };
        let Ok(step) = step.parse::<usize>() else { continue };
        if steps.len() <= step {
            steps.resize_with(step + 1, Rows::new);
        }
        if !path.starts_with('@') {
            continue;
        }
        let field = match property {
            "kind" | "node" | "frame" | "scroll" => property,
            _ => continue,
        };
        let row = steps[step].entry(path.to_owned()).or_default();
        *match field {
            "kind" => &mut row.kind,
            "node" => &mut row.node,
            "frame" => &mut row.frame,
            _ => &mut row.scroll,
        } = payload.to_owned();
    }
    steps
}

fn plain(kind: &str) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut store, mut held) = (String::new(), 0u32, 0);
    for b in kind.trim_start_matches('s').bytes().filter(|&b| b != b'=') {
        store = store << 6 | LETTERS.iter().position(|&l| l == b).unwrap_or(0) as u32;
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((store >> held) as u8 as char);
            store &= (1 << held) - 1;
        }
    }
    out.to_lowercase()
}

fn own(page: &PageLayout, session: &Session<'_>, e: u32, path: String, rows: &mut Rows) {
    let node = page.layout.n(e);
    let f = node.frame;
    let (offset, content) = (page.layout.offset(e), page.layout.content(e));
    let instance = page.instance(e).unwrap() as usize;
    for (i, &child) in page.layout.children(e).iter().enumerate() {
        own(page, session, child, format!("{path}.{i}"), rows);
    }
    rows.insert(
        path,
        Row {
            kind: format!("{:?}", node.kind).to_lowercase(),
            node: format!("i{}", session.instances()[instance].node.0),
            frame: numbers(&[f.x, f.y, f.width, f.height]),
            scroll: numbers(&[offset.x, offset.y, content.width, content.height]),
        },
    );
}

fn first_scrollable(page: &PageLayout, e: u32, x: f64, y: f64, view: Size) -> Option<u32> {
    use loom_runtime::layout::style::flag;
    use loom_runtime::layout::tree::Kind;
    let node = page.layout.n(e);
    if page.layout.style(e).has(flag::HIDDEN) {
        return None;
    }
    let (x, y) = (x + node.frame.x, y + node.frame.y);
    let furthest = match node.kind {
        Kind::Scroll => page.layout.max_offset(e),
        Kind::HScroll => page.layout.content(e).width - node.frame.width,
        _ => 0.0,
    };
    let shown = x < view.width
        && y < view.height
        && x + node.frame.width > 0.0
        && y + node.frame.height > 0.0;
    if furthest > 0.0 && shown {
        return Some(e);
    }
    let offset = page.layout.offset(e);
    let children = page.layout.children(e).iter();
    children
        .copied()
        .find_map(|child| first_scrollable(page, child, x - offset.x, y - offset.y, view))
}

fn difference(want: &Rows, got: &Rows) -> Option<String> {
    let mut paths: Vec<&String> = want.keys().chain(got.keys()).collect();
    paths.sort();
    paths.dedup();
    for path in paths {
        let (Some(w), Some(g)) = (want.get(path), got.get(path)) else {
            let side = if want.contains_key(path) { "swift" } else { "rust" };
            return Some(format!("{path} only in {side}"));
        };
        let kind = plain(&w.kind);
        if kind != g.kind || w.node != g.node {
            return Some(format!("{path} {kind} {} against {} {}", w.node, g.kind, g.node));
        }
        for (what, w, g) in [("frame", &w.frame, &g.frame), ("scroll", &w.scroll, &g.scroll)] {
            if w != g {
                return Some(format!("{path} {kind} {what} {} against {}", shown(w), shown(g)));
            }
        }
    }
    None
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [bundle, record] = &arguments[..] else {
        eprintln!("page_replay BUNDLE TRANSCRIPT < CORE");
        std::process::exit(2);
    };
    let bytes = std::fs::read(format!("{bundle}/page.loomb")).unwrap();
    let steps = transcript(&String::from_utf8(std::fs::read(record).unwrap()).unwrap());
    let mut input = Vec::new();
    std::io::stdin().lock().read_to_end(&mut input).unwrap();
    let mut rest = &input[..];
    let mut session = None;
    let mut page = PageLayout::default();
    let (mut same, mut elements, mut index) = (0, 0, 0);
    let mut blocked = 0;
    let mut stopped: Option<String> = None;
    let mut first: Option<String> = None;
    while let Some((length, tail)) = rest.split_first_chunk::<4>() {
        let (frame, tail) = tail.split_at(u32::from_le_bytes(*length) as usize);
        rest = tail;
        let opens = frame.get(5..9) == Some(b"open");
        if opens {
            page = PageLayout::default();
            page.layout.scale = 1.0;
            page.row_keep = Some(4.0);
        }
        let want = &steps[index];
        let sides: Vec<f64> = steps[index].get("@0").map_or(vec![0.0; 4], |root| {
            root.frame.trim_matches(['[', ']']).split(',').map(number).collect()
        });
        let viewport = Size { width: sides[2], height: sides[3] };
        let scrolls = frame.get(5..).is_some_and(|f| f.starts_with(b"scrollIfPresent"));
        if scrolls && session.is_some() {
            let target = first_scrollable(&page, page.root(), 0.0, 0.0, viewport);
            if let Some(target) = target {
                page.scroll_by(target, 240.0);
            }
        }
        let mut laid = Ok(());
        let step = proof::step_with(&mut session, &bytes, frame, scrolls, |session| {
            for _ in 0..1 + opens as usize {
                if laid.is_ok() {
                    laid = page
                        .show(session, &mut page_layout::Cells, viewport)
                        .map_err(|e| format!("{e:?}"));
                }
            }
            Ok(())
        });
        match step {
            Ok(true) => {}
            Ok(false) => {
                blocked += 1;
                index += 1;
                continue;
            }
            Err(error) => {
                blocked += 1;
                stopped.get_or_insert(match laid {
                    Ok(()) => error,
                    Err(cause) => format!("layout: {cause}"),
                });
                session = None;
                index += 1;
                continue;
            }
        }
        let open = session.as_ref().unwrap();
        let outcome = laid.and_then(|()| {
            let mut got = Rows::new();
            own(&page, open, page.root(), "@0".to_owned(), &mut got);
            match difference(want, &got) {
                Some(text) => Err(text),
                None => Ok(got.len()),
            }
        });
        match outcome {
            Ok(count) => {
                same += 1;
                elements += count;
            }
            Err(error) => {
                first.get_or_insert_with(|| format!("step {index}: {error}"));
            }
        }
        index += 1;
    }
    let all = index > 0 && same == index && index == steps.len();
    println!(
        "{}\t{same}/{}\t{blocked}\t{elements}\t{}\t{}",
        if all {
            "same"
        } else if first.is_none() {
            "blocked"
        } else {
            "differs"
        },
        steps.len(),
        first.unwrap_or_default(),
        stopped.unwrap_or_default()
    );
    std::process::exit(!all as i32);
}
