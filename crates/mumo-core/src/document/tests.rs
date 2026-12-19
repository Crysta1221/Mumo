use super::*;
use crate::{
    harness::types::RunTurnInput,
    paths::AppPaths,
    test_http::{Response, serve},
};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

fn fixture(rotated: bool) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let font =
        doc.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let icc = doc.add_object(Stream::new(
        dictionary! {"N"=>3,"Alternate"=>"DeviceRGB"},
        vec![0; 128],
    ));
    let image = doc.add_object(Stream::new(
        dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>2,"Height"=>2,
        "BitsPerComponent"=>8,"ColorSpace"=>vec![Object::Name(b"ICCBased".to_vec()),icc.into()]},
        vec![127; 12],
    ));
    let resources = dictionary! {"Font"=>dictionary!{"F"=>font}};
    let dims = vec![0.into(), 0.into(), 300.into(), 150.into()];
    let text = b"BT /F 14 Tf 2 Tc 3 Tw 20 100 Td [(Source ) 20 (UNIT)] TJ ET".to_vec();
    let inner=doc.add_object(Stream::new(dictionary!{"Type"=>"XObject","Subtype"=>"Form","BBox"=>dims.clone(),"Resources"=>resources},text));
    let outer = doc.add_object(Stream::new(
        dictionary! {"Type"=>"XObject","Subtype"=>"Form","BBox"=>dims.clone(),
        "Resources"=>dictionary!{"XObject"=>dictionary!{"Inner"=>inner}}},
        b"/Inner Do".to_vec(),
    ));
    let contents=doc.add_object(Stream::new(Dictionary::new(),
        b"0.9 0.95 1 rg 15 90 160 26 re f 0 g 0.5 w 10 50 m 275 50 l S /Shared Do q 20 0 0 20 160 15 cm /Im Do Q BT /F 12 Tf 3 Tr 18 20 Td (hidden OCR) Tj ET".to_vec()));
    let link=doc.add_object(dictionary!{"Type"=>"Annot","Subtype"=>"Link","Rect"=>vec![10.into(),10.into(),20.into(),20.into()],
        "A"=>dictionary!{"S"=>"URI","URI"=>Object::string_literal("https://example.com")}});
    let res=doc.add_object(dictionary!{"Font"=>dictionary!{"F"=>font},"XObject"=>dictionary!{"Shared"=>outer,"Im"=>image}});
    let page = dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>contents,"Annots"=>vec![link.into()]};
    let mut p1 = page.clone();
    if rotated {
        p1.set("Rotate", 90);
        p1.set("UserUnit", 2);
    }
    let p1 = doc.add_object(p1);
    let p2 = doc.add_object(page);
    doc.set_object(pages,dictionary!{"Type"=>"Pages","Count"=>2,"Kids"=>vec![p1.into(),p2.into()],"Resources"=>res,"MediaBox"=>dims});
    let outlines = doc.add_object(dictionary! {"Type"=>"Outlines","Count"=>0});
    let meta = doc.add_object(Stream::new(
        dictionary! {"Type"=>"Metadata","Subtype"=>"XML"},
        b"<x/>".to_vec(),
    ));
    let catalog = doc.add_object(
        dictionary! {"Type"=>"Catalog","Pages"=>pages,"Outlines"=>outlines,"Metadata"=>meta},
    );
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn document_input(base: &str) -> RunTurnInput {
    let config = json!({
        "provider": {"providerId": "test", "kind": "openai_compat", "authMode": "none",
            "baseUrl": format!("{base}/v1"), "model": "pdf-test"},
        "sourceLang": "英語", "sourceLangEng": "English", "targetLang": "日本語",
        "targetLangEng": "Japanese", "targetLangCode": "ja", "styleName": "お任せ",
        "showNotes": true
    });
    serde_json::from_value(json!({
        "currentMode": "talk", "autoMode": true, "approach": "自然", "detail": "標準",
        "glossaryEnabled": true, "glossaryEntries": [{"source": "Project", "target": "計画"}],
        "text": "Unrelated draft", "quote": {"intent": "adjust", "text": "Unrelated quote"},
        "modeTargets": {"translate": config, "talk": config, "learn": config},
        "knownLanguages": []
    }))
    .unwrap()
}

#[tokio::test]
async fn pdf_translation_shares_context_safely_and_retries_only_the_unchanged_chunk() {
    let stream = |text| {
        let delta = json!({"choices": [{"delta": {"content": text}}]});
        Response {
            status: "200 OK",
            content_type: "text/event-stream",
            extra_headers: String::new(),
            body: format!("data: {delta}\n\ndata: [DONE]\n\n").into_bytes(),
        }
    };
    let (base, server) = serve(vec![stream("Project"), stream("計画"), stream("概要")]).await;
    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(root.path(), root.path());
    let mut pdf = PdfDocument::open(fixture(false)).unwrap();
    pdf.pages[0].blocks[0].source = "Project".into();
    let duplicate = pdf.pages[0].blocks[0].clone();
    pdf.pages[0].blocks.push(duplicate);
    pdf.pages[1].blocks[0].source = "Summary".into();
    let mut progress = Vec::new();
    let reply = translate(
        &pdf,
        &paths,
        document_input(&base),
        &CancellationToken::new(),
        |completed, total| progress.push((completed, total)),
    )
    .await
    .unwrap();
    assert_eq!(progress, [(0, 2), (1, 2), (2, 2)]);
    assert_eq!(reply.pages[0].blocks[0].translation, "計画");
    assert_eq!(reply.pages[0].blocks[1].translation, "計画");
    assert_eq!(reply.pages[1].blocks[0].translation, "概要");
    let requests = server.await.unwrap();
    let prompts: Vec<Value> = requests
        .iter()
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect();
    for (i, prompt) in prompts.iter().enumerate() {
        let system = prompt["messages"][0]["content"].as_str().unwrap();
        let user = prompt["messages"][1]["content"].as_str().unwrap();
        assert_eq!(system.contains("short headings"), i == 1);
        assert!(user.contains("<GLOSSARY>"));
        assert!(user.contains("計画"));
        assert_eq!(user.contains("Summary"), i == 2);
        assert_eq!(user.contains("<DOCUMENT_CONTEXT>"), i == 2);
        assert!(!user.contains("Unrelated"));
    }
}

#[tokio::test]
async fn alternative_pdf_translation_removes_reasoning_and_rejects_prompt_echoes() {
    let answer = |text| {
        Response::json(
            "200 OK",
            json!({
                "choices": [{"message": {"role": "assistant", "content": text}}]
            }),
        )
    };
    let (base, server) = serve(vec![
        answer("<think>private notes</think>別の訳"),
        answer("Produce a distinct, concise alternative translation of Source into Target."),
    ])
    .await;
    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(root.path(), root.path());
    let pdf = PdfDocument::open(fixture(false)).unwrap();
    let alternative = || translate_passage(&paths, document_input(&base), pdf.pages(), 0, 0, true);
    assert_eq!(alternative().await.unwrap(), "別の訳");
    assert!(
        alternative()
            .await
            .unwrap_err()
            .starts_with("HARNESS_RESPONSE_BLOCKED:")
    );
    assert_eq!(server.await.unwrap().len(), 2);
}

#[test]
fn translated_form_keeps_other_instances_images_links_and_ocr() {
    let before = fixture(false);
    let pdf = PdfDocument::open(before.clone()).unwrap();
    assert_eq!(pdf.original_bytes(), before);
    let first = &pdf.pages()[0];
    assert_eq!(first.blocks.len(), 1);
    assert_eq!(first.blocks[0].source, "Source UNIT");
    let background = pdf.render_background(0, 300).unwrap();
    let original = pdf.render_page(0, 300).unwrap();
    assert_ne!(original.pixels, background.pixels);
    let mut reply = DocumentReply::new("en".into(), pdf.pages().to_vec());
    reply.pages[0].blocks[0].translation = "Revised".into();
    let output = pdf
        .export(&reply, &CancellationToken::new(), |_, _| {})
        .unwrap();
    let after = PdfDocument::open(output.clone()).unwrap();
    assert_eq!(after.pages()[0].blocks[0].source, "Revised");
    assert_eq!(after.pages()[1].blocks[0].source, "Source UNIT");
    assert_eq!(
        pdf.render_page(1, 300).unwrap().pixels,
        after.render_page(1, 300).unwrap().pixels
    );
    let old = Document::load_mem(&before).unwrap();
    let new = Document::load_mem(&output).unwrap();
    for (id, obj) in &old.objects {
        let Some(dict) = obj
            .as_dict()
            .ok()
            .or_else(|| obj.as_stream().ok().map(|s| &s.dict))
        else {
            continue;
        };
        if dict.has(b"N")
            || [b"Image".as_slice(), b"XML", b"Link"].contains(
                &dict
                    .get(b"Subtype")
                    .and_then(Object::as_name)
                    .unwrap_or_default(),
            )
            || dict.get(b"Type").and_then(Object::as_name).ok() == Some(b"Outlines")
        {
            assert_eq!(new.objects[id], *obj);
        }
    }
    let content = new.get_page_content(new.get_pages()[&1]);
    assert!(String::from_utf8_lossy(&content).contains("hidden OCR"));
    assert!(
        new.objects
            .values()
            .any(|o| o.as_dict().is_ok_and(|d| d.has(b"ToUnicode")))
    );
}

#[test]
fn selected_glyphs_preserve_spacing_across_a_tj_array() {
    let pdf = PdfDocument::open(fixture(false)).unwrap();
    let ir = &pdf.analysis[0];
    let protected = ir.runs.iter().find(|r| r.text == "UNIT").unwrap();
    let mut sel = redact::Selection::default();
    let first = &ir.runs[0];
    sel.select(first, |g| g.center.0 >= first.glyphs[2].center.0);
    let mut doc = Document::load_mem(&pdf.original).unwrap();
    let page = doc.get_pages()[&1];
    redact::process_page(&mut doc, page, &mut redact::Pass::Remove(&sel)).unwrap();
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let after = PdfDocument::open(bytes).unwrap();
    let moved = after.analysis[0]
        .runs
        .iter()
        .find(|r| r.text == "UNIT")
        .unwrap();
    assert!((protected.bounds.x - moved.bounds.x).abs() < 0.001);
    assert!(after.analysis[0].runs.iter().any(|r| r.text == "So"));
}

#[test]
fn rotation_cjk_copy_and_atomic_save() {
    let pdf = PdfDocument::open(fixture(true)).unwrap();
    let mut reply = DocumentReply::new("ja".into(), pdf.pages().to_vec());
    reply.pages[0].blocks[0].translation = "文書".into();
    let bytes = pdf
        .export(&reply, &CancellationToken::new(), |_, _| {})
        .unwrap();
    let after = PdfDocument::open(bytes.clone()).unwrap();
    assert!(after.pages()[0].blocks.iter().any(|b| b.source == "文書"));
    let src = &pdf.pages()[0].blocks[0];
    let dst = &after.pages()[0].blocks[0];
    assert!((src.bounds.x - dst.bounds.x).abs() < 1.0);
    assert!((src.baseline.unwrap() - dst.baseline.unwrap()).abs() < 1.0);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("out.pdf");
    save_pdf(&file, &bytes).unwrap();
    assert!(save_pdf(&file, b"invalid").is_err());
    assert_eq!(std::fs::read(file).unwrap(), bytes);
}

#[test]
fn empty_export_is_byte_identical_and_cancellation_stops_work() {
    let bytes = fixture(false);
    let pdf = PdfDocument::open(bytes.clone()).unwrap();
    let reply = DocumentReply::new("ja".into(), pdf.pages().to_vec());
    assert_eq!(
        pdf.export(&reply, &CancellationToken::new(), |_, _| {})
            .unwrap(),
        bytes
    );
    let token = CancellationToken::new();
    token.cancel();
    assert!(pdf.export(&reply, &token, |_, _| panic!()).is_err());
}

#[test]
fn translated_preview_matches_the_exported_page_at_different_sizes() {
    let pdf = PdfDocument::open(fixture(true)).unwrap();
    let mut reply = DocumentReply::new("ja".into(), pdf.pages().to_vec());
    reply.pages[0].blocks[0].translation = "文書".into();
    let cancel = CancellationToken::new();
    let preview = pdf
        .prepare_translated_page(0, &reply.pages[0], &reply.target, &cancel)
        .unwrap();
    let exported_bytes = pdf.export(&reply, &cancel, |_, _| {}).unwrap();
    assert!(preview.encoded_len() < exported_bytes.len());
    let exported = parse(Arc::new(exported_bytes)).unwrap();
    for width in [192, 600] {
        let image = preview.render(width).unwrap();
        let expected = render(&exported, 0, width).unwrap();
        assert_eq!(
            (image.width, image.height),
            (expected.width, expected.height)
        );
        assert_eq!(image.pixels, expected.pixels);

        let fast_translated = PdfDocument::render_page_preview(
            fixture(true),
            0,
            width,
            &reply.pages[0],
            &reply.target,
            &cancel,
        )
        .unwrap();
        assert_eq!(fast_translated.pixels, expected.pixels);

        let fast_original = PdfDocument::render_page_preview(
            fixture(true),
            1,
            width,
            &reply.pages[1],
            &reply.target,
            &cancel,
        )
        .unwrap();
        let expected_original = pdf.render_page(1, width).unwrap();
        assert_eq!(fast_original.pixels, expected_original.pixels);
    }
}

#[test]
fn both_preview_paths_use_the_requested_page_when_isolation_is_unavailable() {
    let mut source = Document::load_mem(&fixture(false)).unwrap();
    let root = source.trailer.get(b"Root").unwrap().as_reference().unwrap();
    source
        .get_dictionary_mut(root)
        .unwrap()
        .set("AcroForm", dictionary! {"Fields" => Vec::<Object>::new()});
    let mut bytes = Vec::new();
    source.save_to(&mut bytes).unwrap();
    let pdf = PdfDocument::open(bytes.clone()).unwrap();
    let mut reply = DocumentReply::new("en".into(), pdf.pages().to_vec());
    reply.pages[1].blocks[0].translation = "Revised".into();
    let cancel = CancellationToken::new();
    let preview = pdf
        .prepare_translated_page(1, &reply.pages[1], &reply.target, &cancel)
        .unwrap()
        .render(300)
        .unwrap();
    let fast =
        PdfDocument::render_page_preview(bytes, 1, 300, &reply.pages[1], &reply.target, &cancel)
            .unwrap();
    let exported = parse(Arc::new(pdf.export(&reply, &cancel, |_, _| {}).unwrap())).unwrap();
    let expected = render(&exported, 1, 300).unwrap();
    assert_ne!(pdf.render_page(1, 300).unwrap().pixels, expected.pixels);
    assert_eq!(preview.pixels, expected.pixels);
    assert_eq!(fast.pixels, expected.pixels);
}

fn layout_fixture(operations: &[u8]) -> Vec<u8> {
    let mut pdf = Document::with_version("1.7");
    let pages = pdf.new_object_id();
    let regular =
        pdf.add_object(dictionary! {"Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>"Helvetica"});
    let bold = pdf
        .add_object(dictionary! {"Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>"Helvetica-Bold"});
    let mono =
        pdf.add_object(dictionary! {"Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>"Courier"});
    let contents = pdf.add_object(Stream::new(Dictionary::new(), operations.to_vec()));
    let page = pdf.add_object(dictionary! {
        "Type"=>"Page", "Parent"=>pages, "Contents"=>contents,
        "Resources"=>dictionary! {"Font"=>dictionary! {"F"=>regular, "B"=>bold, "M"=>mono}},
        "MediaBox"=>vec![0.into(), 0.into(), 600.into(), 800.into()],
    });
    pdf.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages", "Count"=>1, "Kids"=>vec![Object::Reference(page)]}.into(),
    );
    let catalog = pdf.add_object(dictionary! {"Type"=>"Catalog", "Pages"=>pages});
    pdf.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

#[test]
fn staggered_columns_read_as_paragraphs_around_spanning_headings() {
    let pdf = PdfDocument::open(layout_fixture(
        br#"
        BT /B 18 Tf 55 758 Td (A Study of Two Columns and Their Logical Reading Order) Tj ET
        BT /F 10 Tf 55 710 Td (The) Tj 1 0 0 1 82 710 Tm (left column documents informa-) Tj ET
        BT /F 10 Tf 328 704 Td (The right column describes separate) Tj ET
        BT /F 10 Tf 55 695 Td (tion needed by every reader.) Tj ET
        BT /F 10 Tf 328 689 Td (material about a different subject.) Tj ET
        BT /B 18 Tf 55 650 Td (A Full-Width Divider Before the Remaining Paragraphs) Tj ET
        BT /F 10 Tf 328 610 Td (Additional details on the right) Tj ET
        BT /F 10 Tf 55 605 Td (Additional details on the left) Tj ET
        BT /F 10 Tf 328 595 Td (continue in their own column.) Tj ET
        BT /F 10 Tf 55 590 Td (are kept together below the divider.) Tj ET
        "#,
    ))
    .unwrap();

    let passages: Vec<_> = pdf.pages()[0]
        .blocks
        .iter()
        .filter(|b| !b.fixed)
        .map(|b| b.source.as_str())
        .collect();
    assert_eq!(
        passages,
        [
            "A Study of Two Columns and Their Logical Reading Order",
            "The left column documents information needed by every reader.",
            "The right column describes separate material about a different subject.",
            "A Full-Width Divider Before the Remaining Paragraphs",
            "Additional details on the left are kept together below the divider.",
            "Additional details on the right continue in their own column.",
        ]
    );
}

#[test]
fn layout_preserves_notation_and_separates_captions_cells_and_list_items() {
    let pdf = PdfDocument::open(layout_fixture(
        br#"
        BT /F 12 Tf 55 730 Td (Pipeline ) Tj /B 12 Tf (configuration) Tj
           /F 12 Tf ( remains stable across runs.) Tj ET
        BT /F 12 Tf 55 680 Td (Figure 1: Measured latency) Tj ET
        BT /F 12 Tf 55 665 Td (Backend) Tj ET
        BT /F 12 Tf 300 665 Td (Runtime) Tj ET
        BT /F 12 Tf 55 650 Td (Reference implementation) Tj ET
        BT /F 12 Tf 300 650 Td (28.5 ms) Tj ET
        BT /F 12 Tf 55 635 Td (Alternative implementation) Tj ET
        BT /F 12 Tf 300 635 Td (27.6 ms) Tj ET
        BT /F 12 Tf 55 594 Td (The following equation introduces) Tj ET
        BT /F 12 Tf 240 580 Td (E = mc2) Tj ET
        BT /F 6 Tf 250 576 Td (t) Tj ET
        BT /F 12 Tf 55 566 Td (the relationship used throughout.) Tj ET
        BT /M 12 Tf 55 530 Td (let value = compute\(\);) Tj ET
        BT /M 12 Tf 55 515 Td (for block in page:) Tj ET
        BT /M 12 Tf 300 515 Td (MAX_SEGMENTS) Tj ET
        BT /F 12 Tf 55 500 Td (1. Compile the native application) Tj ET
        BT /F 12 Tf 63 487 Td (with the selected toolchain.) Tj ET
        BT /F 12 Tf 55 475 Td (2. Check the generated package) Tj ET
        "#,
    ))
    .unwrap();
    let passages = &pdf.pages()[0].blocks;
    assert_eq!(
        passages
            .iter()
            .map(|b| (b.source.as_str(), b.fixed))
            .collect::<Vec<_>>(),
        [
            ("Pipeline configuration remains stable across runs.", false),
            ("Figure 1: Measured latency", false),
            ("Backend", false),
            ("Runtime", false),
            ("Reference implementation", false),
            ("28.5 ms", true),
            ("Alternative implementation", false),
            ("27.6 ms", true),
            ("The following equation introduces", false),
            ("E = mc2", true),
            ("t", true),
            ("the relationship used throughout.", false),
            ("let value = compute();", true),
            ("for block in page:", true),
            ("MAX_SEGMENTS", true),
            (
                "1. Compile the native application with the selected toolchain.",
                false
            ),
            ("2. Check the generated package", false),
        ]
    );
    assert_eq!(passages[0].ink.len(), 3);

    let mut reply = DocumentReply::new("ja".into(), pdf.pages().to_vec());
    reply.pages[0].blocks[0].translation = "構成は実行を繰り返しても変わりません。".into();
    reply.pages[0].blocks[4].translation = "参照実装".into();
    let exported = pdf
        .export(&reply, &CancellationToken::new(), |_, _| {})
        .unwrap();
    let reopened = PdfDocument::open(exported).unwrap();
    let sources: Vec<_> = reopened.analysis[0]
        .runs
        .iter()
        .map(|r| r.text.as_str())
        .collect();
    // Font metrics and shaping can split translated text across multiple PDF runs.
    let extracted = sources.concat();
    for translated in ["構成は実行を繰り返しても変わりません。", "参照実装"]
    {
        assert!(
            extracted.contains(translated),
            "reopened text is missing {translated:?}: {sources:?}"
        );
    }
    assert!(sources.contains(&"28.5 ms"));
    assert!(sources.contains(&"E = mc2"));
    assert!(!sources.contains(&"configuration"));
}
