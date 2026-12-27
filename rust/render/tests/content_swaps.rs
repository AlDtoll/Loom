#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    binary::DecodeProfile,
    display::{Grid, Scene, Stage},
    document::decode,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
    },
    model::Trust,
    session::{Event, Session},
};

struct Lines;
impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let width = item.text.len() as f64 * 8.;
        TextAnswer { size: Size { width, height: 16. }, reusable: true }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

#[test]
fn leaving_content_is_measured_from_its_nearest_painted_layer() {
    let source = r##"
state above = 0
state label = "one"
on next() { above = 20; label = "two" }
VStack(spacing: 0, alignment: .leading) {
    Rect().frame(width: 10, height: above)
    ZStack(alignment: .topLeading) { Text(label).contentTransition("push") }.frame(width: 50, height: 30)
    ZStack(alignment: .topLeading) { Text(label).contentTransition("push") }.frame(width: 50, height: 30).background("#FF0000")
}.frame(width: 50, height: 100).justify(.start)
"##;
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 50., height: 100. };
    let mut scene = Scene::default();
    let mut bases = Vec::new();
    for time in [0., 1.] {
        page.show(&mut session, &mut Lines, size).unwrap();
        page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
        bases.push(scene.swaps().iter().map(|swap| swap.base).collect::<Vec<_>>());
        session.step(&[Event::Handler("next", &[])]).unwrap();
    }
    assert!(scene.swaps().iter().all(|swap| swap.motion.is_some()));
    assert_eq!(bases, [[[0., 0.], [0., 30.]], [[0., 0.], [0., 50.]]]);
}
