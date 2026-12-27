use super::*;
use loom_ascii_3d::Config;

pub struct AsciiStyle {
    pub config: Config<'static>,
    pub palette: Vec<u32>,
    pub glyphs: [String; 4],
    pub bold: bool,
}

impl Record<'_> {
    pub(super) fn ascii_style(self) -> Option<AsciiStyle> {
        let value = self.get("ascii")?;
        if !self.values.truth(value).ok()? {
            return None;
        }
        let r = Record::new(self.values, value);
        if !r.boolean("enabled", true) {
            return None;
        }
        let mut c = Config::default();
        if let Some(size) = r.get("cell").and_then(|x| r.values.double(x)) {
            c.cell = Config::scalar_cell(size as f32);
        } else if r.list("cell").is_some_and(|v| v.len() == 2) {
            c.cell = r.range("cell", c.cell);
        }
        let pair = |name| {
            let v = r.list(name).filter(|v| v.len() == 2)?;
            Some([r.values.double(v[0])? as f32, r.values.double(v[1])? as f32])
        };
        let color = |name| r.get(name).map(|value| r.color(Some(value), u32::MAX));
        c.edges = r.boolean("edges", true);
        c.crisp = r.boolean("crisp", false);
        c.animate = r.boolean("animate", true);
        c.levels = r.float("levels", 0.) as u8;
        c.stars = r.float("stars", c.stars);
        c.hue_shift = r.float("hueShift", c.hue_shift);
        c.fog = pair("fog");
        c.fog_color = color("fogColor");
        c.background = color("background");
        c.horizon = color("horizon");
        c.shade = r.float("shade", c.shade);
        c.exposure = r.float("exposure", c.exposure);
        c.edge_threshold = r.float("edgeThreshold", c.edge_threshold);
        c.glow = r.float("glow", c.glow);
        c.vignette = r.float("vignette", c.vignette);
        c.quiet = r.float("quiet", c.quiet);
        c.focus = r.float("focus", c.focus);
        c.ground_dim = r.float("groundDim", c.ground_dim);
        c.aerial = r.float("aerial", c.aerial);
        c.aerial_range = pair("aerialRange");
        if let Some(v) = r.get("outline") {
            if let Some(pair) = r
                .list("outline")
                .filter(|a| a.len() == 2 && matches!(a[0], Value::String(_)))
            {
                c.outline = r.number(Some(pair[1]), 1.);
                c.outline_color = Some(r.color(Some(pair[0]), u32::MAX));
            } else if matches!(v, Value::String(_)) {
                c.outline = 1.;
                c.outline_color = color("outline");
            } else {
                c.outline = r.float("outline", if r.boolean("outline", false) { 1. } else { 0. });
            }
        }
        let glyphs = |key, fallback, n| {
            r.text(key)
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback)
                .chars()
                .take(n)
                .collect::<String>()
        };
        let edges = glyphs("edgeGlyphs", "|/-\\", 5);
        Some(AsciiStyle {
            config: c.normalized(),
            palette: r
                .list("palette")
                .unwrap_or_default()
                .iter()
                .take(16)
                .map(|&v| r.color(Some(v), u32::MAX))
                .collect(),
            glyphs: [
                glyphs("ramp", " .:-=+*#%@", 24),
                if edges.chars().count() == 4 {
                    edges
                } else {
                    "|/-\\".to_owned()
                },
                glyphs("water", " .-~=≈", 8),
                glyphs("grass", " .,;!|", 8),
            ],
            bold: r.boolean("bold", false),
        })
    }

    pub(super) fn ascii_node(self) -> u8 {
        match self.text("ascii") {
            Some("water") => 1,
            Some("grass" | "foliage") => 2,
            Some("glow") => 3,
            Some("plain") => 4,
            Some("hero") => 5,
            _ => 0,
        }
    }
}
