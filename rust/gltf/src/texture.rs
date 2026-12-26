use super::{
    image::{Image, decode},
    json::Value,
    scene::vector,
    *,
};
use std::collections::HashMap;

#[derive(Clone, PartialEq)]
pub(super) struct Mapping {
    pub key: String,
    offset: [f64; 2],
    u: [f64; 2],
    v: [f64; 2],
}
impl Default for Mapping {
    fn default() -> Self {
        Self {
            key: "TEXCOORD_0".into(),
            offset: [0., 0.],
            u: [1., 0.],
            v: [0., 1.],
        }
    }
}
impl Mapping {
    pub fn read(info: &Object<'_>, what: &str) -> Result<Option<Self>> {
        let empty = Object::new();
        let ex = if let Some(v) = info.get("extensions") {
            v.object()
                .ok_or_else(|| Malformed(format!("{what} extensions is invalid")))?
        } else {
            &empty
        };
        let raw = ex.get("KHR_texture_transform");
        if raw.is_none() && !info.contains_key("texCoord") {
            return Ok(None);
        }
        let label = format!("{what} KHR_texture_transform");
        let mapping = if let Some(v) = raw {
            v.object()
                .ok_or_else(|| Malformed(format!("{label} is invalid")))?
        } else {
            &empty
        };
        let fallback = info.optional("texCoord", usize::MAX, what)?.unwrap_or(0);
        let set = mapping
            .optional("texCoord", usize::MAX, &label)?
            .unwrap_or(fallback);
        let pair = |key: &str, default| -> Result<[f64; 2]> {
            let Some(v) = mapping.get(key) else {
                return Ok([default; 2]);
            };
            Ok(vector::<2>(v)
                .ok_or_else(|| Malformed(format!("{label} {key} is invalid")))?
                .map(f64::from))
        };
        let offset = pair("offset", 0.)?;
        let [sx, sy] = pair("scale", 1.)?;
        let angle = if let Some(v) = mapping.get("rotation") {
            v.number()
                .ok_or_else(|| Malformed(format!("{label} rotation is invalid")))?
        } else {
            0.
        };
        let (s, c) = angle.sin_cos();
        Ok(Some(Self {
            key: format!("TEXCOORD_{set}"),
            offset,
            u: [c * sx, s * sx],
            v: [-s * sy, c * sy],
        }))
    }
    pub fn apply(&self, uv: &mut [f32; 2], what: &str) -> Result<()> {
        let [u, v] = uv.map(f64::from);
        let axis = |i: usize| self.u[i] * u + self.v[i] * v + self.offset[i];
        *uv = [axis(0) as f32, (1. - axis(1)) as f32];
        if !uv.iter().all(|v| v.is_finite()) {
            return Err(Malformed(format!(
                "{what} transformed {} is not finite",
                self.key
            )));
        }
        Ok(())
    }
}

pub(super) struct Textures<'r, 'a> {
    root: &'r Object<'a>,
    pub entries: Vec<&'r Object<'a>>,
    images: Vec<&'r Object<'a>>,
    options: Options,
    cache: HashMap<(usize, bool), i32>,
    room: usize,
    pub decoded: Vec<Image>,
    coords: Option<HashMap<usize, std::collections::HashSet<&'r str>>>,
}
impl<'r, 'a> Textures<'r, 'a> {
    pub fn new(root: &'r Object<'a>, options: Options) -> Result<Self> {
        Ok(Self {
            root,
            entries: root.list("textures", options.images)?,
            images: root.list("images", options.images)?,
            options,
            cache: HashMap::new(),
            room: options.limits.texture_bytes,
            decoded: Vec::new(),
            coords: None,
        })
    }
    pub fn provides(&mut self, material: usize, key: &str) -> bool {
        let coords = self.coords.get_or_insert_with(|| {
            let mut sets = HashMap::<usize, std::collections::HashSet<&str>>::new();
            for mesh in self
                .root
                .get("meshes")
                .and_then(Value::array)
                .unwrap_or_default()
                .iter()
                .filter_map(Value::object)
            {
                for p in mesh
                    .get("primitives")
                    .and_then(Value::array)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(Value::object)
                {
                    if let Some(index) = p.index("material") {
                        let attrs = p.object("attributes");
                        sets.entry(index)
                            .and_modify(|s| {
                                s.retain(|name| attrs.is_some_and(|a| a.contains_key(*name)))
                            })
                            .or_insert_with(|| {
                                attrs
                                    .into_iter()
                                    .flat_map(|a| a.keys().map(|k| k.as_ref()))
                                    .collect()
                            });
                    }
                }
            }
            sets
        });
        coords.get(&material).is_some_and(|s| s.contains(key))
    }
    pub fn wrap(&self, i: usize) -> u32 {
        let Some(sampler) = self
            .entries
            .get(i)
            .and_then(|t| t.index("sampler"))
            .and_then(|i| self.root.get("samplers")?.array()?.get(i)?.object())
        else {
            return 0;
        };
        let code = |key: &str| match sampler.index(key) {
            Some(33071) => 1,
            Some(33648) => 2,
            _ => 0,
        };
        code("wrapS") | code("wrapT") << 2
    }
    fn source(&self, i: usize) -> Option<usize> {
        let t = self.entries.get(i)?;
        let index = |o: &Object<'_>| o.index("source").filter(|&n| n < self.images.len());
        index(t).or_else(|| {
            let ex = t.object("extensions")?;
            ["EXT_texture_webp", "KHR_texture_basisu", "MSFT_texture_dds"]
                .iter()
                .find_map(|k| index(ex.object(k)?))
        })
    }
    fn image(
        &self,
        i: usize,
        store: &Store<'_>,
        resolve: Option<&Resolver<'_>>,
        alpha: bool,
    ) -> Result<Option<Image>> {
        let m = self.images[i];
        if let Some(v) = m.optional("bufferView", store.view_count(), &format!("image {i}"))? {
            return Ok(store
                .view(v)
                .filter(|d| d.len() <= self.options.image_bytes)
                .and_then(|d| decode(d, self.options, alpha)));
        }
        let Some(uri) = m.string("uri") else {
            return Ok(None);
        };
        match buffers::load(uri, self.options.image_bytes, resolve) {
            Ok(data) => Ok(decode(&data, self.options, alpha)),
            Err(Unsupported(_) | LimitExceeded(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub fn load(
        &mut self,
        texture: usize,
        store: &Store<'_>,
        resolve: Option<&Resolver<'_>>,
        alpha: bool,
    ) -> Result<i32> {
        let Some(i) = self.source(texture) else {
            return Ok(-1);
        };
        let key = (i, alpha);
        if let Some(&id) = self.cache.get(&key) {
            return Ok(id);
        }
        self.cache.insert(key, -1);
        let sibling = self.cache.get(&(i, !alpha)).copied().unwrap_or(-1);
        let full = self.decoded.len() >= self.options.limits.textures;
        if full && sibling < 0 {
            return Ok(-1);
        }
        let Some(image) = self.image(i, store, resolve, alpha)? else {
            return Ok(-1);
        };
        let id = if sibling >= 0 && self.decoded[sibling as usize] == image {
            sibling
        } else {
            if full || image.pixels.len() > self.room {
                return Ok(-1);
            }
            self.room -= image.pixels.len();
            let id = self.decoded.len() as i32;
            self.decoded.push(image);
            id
        };
        self.cache.insert(key, id);
        Ok(id)
    }
}
