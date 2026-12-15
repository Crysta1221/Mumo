//! Resolve PDF preview and extraction fonts against the shared system catalog.

use std::sync::{Arc, OnceLock};

use fontdb::Style;

use super::cache::{database, font_bytes};

pub(in crate::document) fn interpret_settings() -> hayro::hayro_interpret::InterpreterSettings {
    use hayro::hayro_interpret::{InterpreterSettings, font::FontQuery, hayro_cmap::CidFamily};
    static SETTINGS: OnceLock<InterpreterSettings> = OnceLock::new();
    SETTINGS
        .get_or_init(|| {
            let mut settings = InterpreterSettings::default();
            let builtin = settings.font_resolver.clone();
            settings.font_resolver = Arc::new(move |query| {
                let FontQuery::Fallback(q) = query else {
                    return builtin(query);
                };
                let db = database();
                let names = [
                    q.post_script_name.as_deref(),
                    q.font_name.as_deref(),
                    q.font_family.as_deref(),
                ];
                let matched = db.faces().find(|face| {
                    names.iter().flatten().any(|s| {
                        face.post_script_name.eq_ignore_ascii_case(s)
                            || face.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(s))
                    })
                });
                let region = q.character_collection.as_ref().map(|c| &c.family);
                let family = match region {
                    Some(CidFamily::AdobeJapan1) => {
                        if q.is_serif {
                            "Yu Mincho"
                        } else {
                            "Meiryo"
                        }
                    }
                    Some(CidFamily::AdobeGB1) => "Microsoft YaHei",
                    Some(CidFamily::AdobeCNS1) => "Microsoft JhengHei",
                    Some(CidFamily::AdobeKorea1) => "Malgun Gothic",
                    _ => {
                        return matched
                            .and_then(|f| font_bytes(f.id))
                            .map(|(bytes, index)| (bytes as _, index))
                            .or_else(|| builtin(query));
                    }
                };
                let id = matched.map(|f| f.id).or_else(|| {
                    db.query(&fontdb::Query {
                        families: &[fontdb::Family::Name(family)],
                        weight: fontdb::Weight(q.font_weight as u16),
                        style: if q.is_italic {
                            Style::Italic
                        } else {
                            Style::Normal
                        },
                        ..Default::default()
                    })
                });
                id.and_then(font_bytes)
                    .map(|(bytes, index)| (bytes as _, index))
                    .or_else(|| builtin(query))
            });
            settings
        })
        .clone()
}
