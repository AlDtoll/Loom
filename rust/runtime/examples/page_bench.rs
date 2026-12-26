#![forbid(unsafe_code)]
#[allow(dead_code)]
#[path = "page_layout.rs"]
mod page_layout;
#[allow(dead_code)]
#[path = "../../runtime-proof/session.rs"]
mod proof;

use loom_runtime::binary::DecodeProfile;
use loom_runtime::display::{Display, Grid};
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::page::PageLayout;
use loom_runtime::layout::style::flag;
use loom_runtime::layout::tree::Kind;
use loom_runtime::model::{SlotId, Trust};
use loom_runtime::session::{Event, Input, Session};
use std::hint::black_box;
use std::time::Instant;

struct Open<'a> {
    session: Session<'a>,
    page: PageLayout,
    display: Display,
    viewport: Size,
}

impl<'a> Open<'a> {
    fn new(bytes: &'a [u8], state: &[(SlotId, Input<'_>)], viewport: Size) -> Self {
        let document = decode(bytes, DecodeProfile::Bundled).unwrap();
        let session = Session::open_with_state(document, Trust::App, state).unwrap();
        let mut page = PageLayout::default();
        page.layout.scale = 1.0;
        page.row_keep = Some(4.0);
        let mut open = Self {
            session,
            page,
            display: Display::default(),
            viewport,
        };
        open.update();
        open
    }

    fn update(&mut self) {
        self.page.show(&mut self.session, &mut page_layout::Cells, self.viewport).unwrap();
        self.page.display(self.viewport, Grid::default(), &mut self.display);
        black_box(self.display.ops.len());
    }

    fn scrollable(&self, e: u32) -> Option<u32> {
        let tree = &self.page.layout.tree;
        if tree.style(e).has(flag::HIDDEN) {
            return None;
        }
        if tree.n(e).kind == Kind::Scroll && tree.max_offset(e) > 0.0 {
            return Some(e);
        }
        tree.children(e).iter().find_map(|&child| self.scrollable(child))
    }
}

fn input(text: &str) -> Input<'_> {
    match text {
        "true" => Input::Bool(true),
        "false" => Input::Bool(false),
        _ => match (text.parse::<i64>(), text.parse::<f64>()) {
            (Ok(v), _) => Input::Int(v),
            (_, Ok(v)) => Input::Double(v),
            _ => Input::Text(text),
        },
    }
}

fn report(name: &str, mut times: Vec<u128>) {
    if times.is_empty() {
        return;
    }
    times.sort_unstable();
    println!("{name}\t{}\t{}", times[times.len() / 2], times[0]);
}

fn timed(count: usize, mut run: impl FnMut(usize)) -> Vec<u128> {
    (0..count)
        .map(|at| {
            let start = Instant::now();
            run(at);
            start.elapsed().as_nanos()
        })
        .collect()
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [bundle, width, height, slot, first, second, mode] = &arguments[..] else {
        eprintln!("page_bench BUNDLE WIDTH HEIGHT SLOT FIRST SECOND time|hold");
        std::process::exit(2);
    };
    let bytes = std::fs::read(format!("{bundle}/page.loomb")).unwrap();
    let viewport = Size {
        width: width.parse().unwrap(),
        height: height.parse().unwrap(),
    };
    let core = std::fs::read(format!("{bundle}/core")).unwrap();
    let length = u32::from_le_bytes(core[..4].try_into().unwrap()) as usize;
    let mut held = None;
    let mut run = |state: &[(SlotId, Input<'_>)]| {
        if mode == "time" {
            report("open", timed(15, |_| drop(black_box(Open::new(&bytes, state, viewport)))));
        }
        held = Some(Open::new(&bytes, state, viewport));
        Ok(())
    };
    proof::with_state(&bytes, &core[4..4 + length], &mut run).unwrap();
    drop(core);
    let mut open = held.unwrap();
    if mode == "hold" {
        println!("ready");
        let _ = std::io::stdin().read_line(&mut String::new());
        black_box(&open);
        return;
    }
    let document = open.session.document();
    let mut slots = document.slots.iter();
    let index = slots.position(|s| document.constants.string(s.name) == Some(slot));
    let slot = SlotId(index.unwrap() as u32);
    report(
        "change",
        timed(200, |at| {
            let value = input(if at % 2 == 0 { second } else { first });
            open.session.step(&[Event::Set(slot, value)]).unwrap();
            open.update();
        }),
    );
    if let Some(target) = open.scrollable(open.page.root()) {
        let back = open.page.layout.offset(target).y > 0.0;
        let distance = if back { -40.0 } else { 40.0 };
        report(
            "scroll",
            timed(300, |_| {
                open.page.scroll_by(target, distance);
                open.update();
            }),
        );
    }
    report(
        "idle",
        timed(1000, |_| {
            open.session.step(&[]).unwrap();
            open.update();
        }),
    );
    println!("counts\t{}\t{}", open.session.instances().len(), open.display.ops.len());
}
