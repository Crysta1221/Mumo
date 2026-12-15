use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, anyhow, ensure};
use lopdf::{
    Dictionary, Document, Object, ObjectId, Stream,
    content::{Content, Operation},
};

use super::extract::{Glyph, Run};
use hayro::hayro_interpret::hayro_cmap::{self, CMap, CMapName};
use std::sync::Arc;

pub(super) const CONTENT_LIMIT: usize = 128 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Selection(BTreeMap<usize, Vec<(u32, f32, bool)>>);

impl Selection {
    pub fn select(&mut self, run: &Run, mut take: impl FnMut(&Glyph) -> bool) -> bool {
        let mut matched = false;
        let selected = self.0.entry(run.id).or_insert_with(|| {
            run.glyphs
                .iter()
                .map(|g| (g.code, g.advance, false))
                .collect()
        });
        for (item, glyph) in selected.iter_mut().zip(&run.glyphs) {
            if take(glyph) {
                item.2 = true;
                matched = true;
            }
        }
        matched
    }
}

pub(super) enum Pass<'a> {
    Mark,
    Remove(&'a Selection),
}

fn resolve<'a>(doc: &'a Document, value: &'a Object) -> Result<&'a Object> {
    Ok(doc.dereference(value)?.1)
}

pub(super) fn resource_dict(doc: &Document, dict: &Dictionary, key: &[u8]) -> Result<Dictionary> {
    match dict.get(key) {
        Ok(object) => Ok(resolve(doc, object)?.as_dict()?.clone()),
        Err(_) => Ok(Dictionary::new()),
    }
}

pub(super) fn page_resources(doc: &Document, id: ObjectId) -> Result<Dictionary> {
    let mut at = id;
    let mut seen = HashSet::new();
    while seen.insert(at) {
        let dict = doc.get_dictionary(at)?;
        if dict.has(b"Resources") {
            return resource_dict(doc, dict, b"Resources");
        }
        let Ok(parent) = dict.get(b"Parent") else {
            return Ok(Dictionary::new());
        };
        at = parent.as_reference()?;
    }
    anyhow::bail!("PDFのページツリーが循環しています。")
}

pub(super) fn free_name(dict: &Dictionary, stem: &str) -> Vec<u8> {
    if !dict.has(stem.as_bytes()) {
        return stem.as_bytes().to_vec();
    }
    (1..)
        .map(|n| format!("{stem}{n}").into_bytes())
        .find(|s| !dict.has(s))
        .unwrap()
}

#[derive(Clone, Default)]
struct TextState {
    size: f32,
    char_space: f32,
    word_space: f32,
    render: i64,
    encoding: Option<Encoding>,
}

#[derive(Clone)]
enum Encoding {
    Fixed(usize),
    CMap(Arc<CMap>),
}

fn encoding(doc: &Document, font: &Object) -> Option<Encoding> {
    let dict = resolve(doc, font).ok()?.as_dict().ok()?;
    if dict.get(b"Subtype").ok()?.as_name().ok()? != b"Type0" {
        return Some(Encoding::Fixed(1));
    }
    let obj = resolve(doc, dict.get(b"Encoding").ok()?).ok()?;
    let cmap = match obj {
        Object::Name(name) if matches!(name.as_slice(), b"Identity-H" | b"Identity-V") => {
            return Some(Encoding::Fixed(2));
        }
        Object::Name(name) => CMap::parse(
            hayro_cmap::load_embedded(CMapName::from_bytes(name))?,
            hayro_cmap::load_embedded,
        )?,
        Object::Stream(stream) => {
            CMap::parse(&stream.get_plain_content().ok()?, hayro_cmap::load_embedded)?
        }
        _ => return None,
    };
    Some(Encoding::CMap(Arc::new(cmap)))
}
pub(super) fn process_page(doc: &mut Document, id: ObjectId, pass: &mut Pass<'_>) -> Result<()> {
    let mut bytes = Vec::new();
    for stream in doc.get_page_contents(id) {
        bytes.extend(
            doc.get_object(stream)?
                .as_stream()?
                .get_plain_content_with_limit(CONTENT_LIMIT)?,
        );
        bytes.push(b'\n');
    }
    let mut resources = page_resources(doc, id)?;
    let mut walker = Walker {
        doc,
        pass,
        run: 0,
        ancestors: Vec::new(),
        visits: 0,
    };
    if let Some(content) = walker.rewrite(&bytes, &mut resources, TextState::default())? {
        let stream = walker
            .doc
            .add_object(Stream::new(Dictionary::new(), content));
        let page = walker.doc.get_dictionary_mut(id)?;
        page.set("Resources", resources);
        page.set("Contents", stream);
    }
    Ok(())
}

struct Walker<'a, 'b> {
    doc: &'a mut Document,
    pass: &'a Pass<'b>,
    run: usize,
    ancestors: Vec<ObjectId>,
    visits: usize,
}

impl Walker<'_, '_> {
    fn rewrite(
        &mut self,
        data: &[u8],
        res: &mut Dictionary,
        mut state: TextState,
    ) -> Result<Option<Vec<u8>>> {
        self.visits += 1;
        ensure!(
            self.visits <= 100_000 && self.ancestors.len() <= 64,
            "フォームのネストが深すぎます。"
        );
        let mut xobjects = resource_dict(self.doc, res, b"XObject")?;
        let fonts = resource_dict(self.doc, res, b"Font")?;
        let ext = resource_dict(self.doc, res, b"ExtGState")?;
        let mut stack = Vec::new();
        let mut replaced_forms = HashSet::new();
        let mut used_forms = HashSet::new();
        let mut result = Vec::new();
        let mut changed = false;
        for op in Content::decode_iter(data) {
            let mut op = op?;
            let operands = &op.operands;
            let first = operands.first();
            let number = |n: usize| {
                operands
                    .get(n)
                    .and_then(|o| o.as_float().ok())
                    .unwrap_or_default()
            };
            match op.operator.as_str() {
                "q" => stack.push(state.clone()),
                "Q" => {
                    if let Some(saved) = stack.pop() {
                        state = saved;
                    }
                }
                "Tr" => state.render = number(0) as i64,
                "Tc" => state.char_space = number(0),
                "Tw" => state.word_space = number(0),
                "Tf" => {
                    state.size = number(1);
                    state.encoding = first
                        .and_then(|o| o.as_name().ok())
                        .and_then(|key| fonts.get(key).ok())
                        .and_then(|font| encoding(self.doc, font));
                }
                "gs" => {
                    let gs = first
                        .and_then(|v| v.as_name().ok())
                        .and_then(|key| ext.get(key).ok())
                        .and_then(|v| resolve(self.doc, v).ok())
                        .and_then(|v| v.as_dict().ok());
                    if let Some(pair) = gs
                        .and_then(|d| d.get(b"Font").ok())
                        .and_then(|v| v.as_array().ok())
                        && pair.len() == 2
                    {
                        state.size = pair[1].as_float()?;
                        state.encoding = encoding(self.doc, &pair[0]);
                    }
                }
                "Do" => {
                    let name = first
                        .ok_or_else(|| anyhow!("フォーム名がありません。"))?
                        .as_name()?
                        .to_vec();
                    if let Ok(id) = xobjects.get(&name).and_then(Object::as_reference) {
                        let stream = self.doc.get_object(id)?.as_stream()?;
                        if stream.dict.get(b"Subtype").and_then(Object::as_name).ok()
                            == Some(b"Form")
                        {
                            ensure!(
                                !self.ancestors.contains(&id),
                                "PDFフォームが循環しています。"
                            );
                            let data = stream.get_plain_content_with_limit(CONTENT_LIMIT)?;
                            let mut child_res = if stream.dict.has(b"Resources") {
                                resource_dict(self.doc, &stream.dict, b"Resources")?
                            } else {
                                res.clone()
                            };
                            self.ancestors.push(id);
                            let rewritten = self.rewrite(&data, &mut child_res, state.clone())?;
                            self.ancestors.pop();
                            if let Some(content) = rewritten {
                                let mut child = self.doc.get_object(id)?.as_stream()?.clone();
                                child.set_plain_content(content);
                                child.dict.set("Resources", child_res);
                                let new_id = self.doc.add_object(child);
                                let key = free_name(&xobjects, "MumoForm");
                                xobjects.set(key.clone(), new_id);
                                op.operands[0] = Object::Name(key);
                                replaced_forms.insert(name.clone());
                                changed = true;
                            }
                        }
                    }
                    used_forms.insert(op.operands[0].as_name()?.to_vec());
                }
                "Tj" | "TJ" | "'" | "\"" => {
                    if op.operator == "\"" {
                        state.word_space = number(0);
                        state.char_space = number(1);
                    }
                    // Clipping glyphs contribute to subsequent artwork and must survive an edit.
                    if (0..=2).contains(&state.render) && state.size.abs() > 0.0001 {
                        let (replacement, edited) = self.show(&op, &state)?;
                        if edited {
                            result.extend(replacement);
                            changed = true;
                            continue;
                        }
                    }
                }
                _ => {}
            }
            result.push(op);
        }
        if !changed {
            return Ok(None);
        }
        if !replaced_forms.is_empty() {
            for key in replaced_forms.difference(&used_forms) {
                xobjects.remove(key);
            }
            res.set("XObject", xobjects);
        }
        Ok(Some(Content { operations: result }.encode()?))
    }

    fn show(&mut self, op: &Operation, state: &TextState) -> Result<(Vec<Operation>, bool)> {
        let mut result = Vec::new();
        if op.operator == "\"" {
            result.push(Operation::new("Tw", vec![op.operands[0].clone()]));
            result.push(Operation::new("Tc", vec![op.operands[1].clone()]));
        }
        if matches!(op.operator.as_str(), "'" | "\"") {
            result.push(Operation::new("T*", vec![]));
        }
        let last = op
            .operands
            .last()
            .ok_or_else(|| anyhow!("PDFのテキスト命令が無効です。"))?;
        let items = if op.operator == "TJ" {
            last.as_array()?.as_slice()
        } else {
            std::slice::from_ref(last)
        };
        let mut changed = false;
        for item in items {
            let Ok(bytes) = item.as_str() else {
                result.push(Operation::new(
                    "TJ",
                    vec![Object::Array(vec![item.clone()])],
                ));
                continue;
            };
            let id = self.run;
            self.run += 1;
            match self.pass {
                Pass::Mark => {
                    result.push(Operation::new(
                        "BMC",
                        vec![Object::Name(format!("MumoText{id}").into_bytes())],
                    ));
                    result.push(Operation::new("Tj", vec![item.clone()]));
                    result.push(Operation::new("EMC", vec![]));
                    changed = true;
                }
                Pass::Remove(sel)
                    if sel
                        .0
                        .get(&id)
                        .is_some_and(|glyphs| glyphs.iter().any(|g| g.2)) =>
                {
                    result.push(Operation::new(
                        "TJ",
                        vec![Object::Array(rewrite_text(bytes, &sel.0[&id], state)?)],
                    ));
                    changed = true;
                }
                Pass::Remove(_) => result.push(Operation::new("Tj", vec![item.clone()])),
            }
        }
        Ok((result, changed))
    }
}

fn rewrite_text(
    bytes: &[u8],
    glyphs: &[(u32, f32, bool)],
    state: &TextState,
) -> Result<Vec<Object>> {
    let mut start = 0;
    let mut result = Vec::new();
    let mut kept = Vec::new();
    for &(code, width, removed) in glyphs {
        let remaining = &bytes[start..];
        let (decoded, size) = match &state.encoding {
            Some(Encoding::Fixed(n)) if *n <= remaining.len() => {
                (decode_code(&remaining[..*n]), *n)
            }
            Some(Encoding::CMap(cmap)) if !remaining.is_empty() => {
                // Use the same CMap lookup and .notdef consumption as Hayro.
                (1..=4.min(remaining.len()))
                    .find_map(|n| {
                        let value = decode_code(&remaining[..n]);
                        cmap.lookup_cid_code(value, n as u8).map(|_| (value, n))
                    })
                    .unwrap_or((0, 1))
            }
            _ => anyhow::bail!("PDFの文字コード表を解釈できません。"),
        };
        ensure!(decoded == code, "PDFのグリフと文字コードが一致しません。");
        let encoded = &remaining[..size];
        if removed {
            if !kept.is_empty() {
                result.push(Object::String(
                    std::mem::take(&mut kept),
                    lopdf::StringFormat::Hexadecimal,
                ));
            }
            let spacing = state.char_space
                + if encoded == b" " {
                    state.word_space
                } else {
                    0.0
                };
            let adjustment = -(width + 1000.0 * spacing / state.size);
            ensure!(adjustment.is_finite(), "PDFの文字送りが無効です。");
            result.push(Object::Real(f64::from(adjustment)));
        } else {
            kept.extend_from_slice(encoded);
        }
        start += size;
    }
    ensure!(start == bytes.len(), "PDFの文字列をすべて照合できません。");
    if !kept.is_empty() {
        result.push(Object::String(kept, lopdf::StringFormat::Hexadecimal));
    }
    Ok(result)
}

fn decode_code(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |value, b| value << 8 | u32::from(*b))
}
