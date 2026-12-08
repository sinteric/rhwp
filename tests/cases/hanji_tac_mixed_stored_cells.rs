//! 관계형 — 저장 줄 있는 칸과 없는 칸이 섞인 글자처럼 취급 표: 조판 예약과 paint 가 같은 표 높이를 쓴다.
//! 주석 갱신: 2026-12-08 00:40 KST (새 파일, sinteric/rhwp fork main de097d2130 기준)
//!
//! Hanji 는 HWPX 칸 문단을 고칠 때 그 문단의 `linesegarray` 만 지운다. 고친 칸은 재조판되어 행이
//! 자라지만 나머지 칸 문단은 저장 줄을 그대로 갖는다. 수정 전 typeset 은 이 혼합 표의 host 를
//! 저장 줄(선언 표 높이)만큼만 전진시켰고, paint 는 흐름 바닥을 실제 표 하단으로 올렸다.
//! 그 결과 뒤 내용의 조판 예약이 그린 위치보다 작았고(실제 Hanji 저장본 2쪽: 6.32px, 뒤 TAC 표와
//! 2.8px 겹침 `LAYOUT_TABLE_OVERLAP`), 같은 편집을 모든 칸에 적용한 표와 흐름이 달랐다.
//!
//! 입력: 공개 결재문서 `samples/hwpx/opengov/36386761_백제학연구총서위탁판매의뢰목록.hwpx`(1쪽).
//! `pi=4` 4×5 TAC 표, host 는 빈 문단의 저장 줄 하나(lh 9860HU = 선언 표 높이 + 바깥 여백).
//! 시험 안에서 Hanji 와 같은 XML 편집을 한다: 첫 칸 "연번" 문단의 글을 늘리고 그 문단의
//! `linesegarray` 만 지운다. 대조군은 (a) 같은 글 편집 + 표의 모든 칸 `linesegarray` 제거,
//! (b) 글은 그대로 두고 첫 칸 `linesegarray` 만 제거(행이 자라지 않는 반례), (c) 원본이다.
//!
//! - 관계형: 혼합 표의 뒤 문단(`pi=5`)은 표 아래끝보다 위에서 시작하지 않는다.
//! - 관계형: 조판 단 사용 높이(`usedHeight`)는 paint 한 마지막 글줄의 아래끝을 덮는다.
//! - 관계형: 혼합 표의 흐름(뒤 문단 위끝·단 사용 높이)은 모든 칸을 재조판한 대조군 (a) 와 같다.
//! - 관계형: 재조판 칸이 선언 행 안에 드는 반례 (b) 는 원본 (c) 와 배치가 같다(저장 줄을 따른다).
//! - 관계형: 쪽 안 표 겹침 기록이 없다.
//!
//! 합성 편집 계약이다(한컴 출력 증거 아님). 편집한 저장본의 독립 한컴 Print PDF 가 없어 시각
//! 측정은 비해당이며 절대 px 좌표를 고정하지 않는다. 기대값은 같은 문서의 대조군 배치와의 관계다.
#![cfg(not(target_arch = "wasm32"))]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const SAMPLE: &str = "samples/hwpx/opengov/36386761_백제학연구총서위탁판매의뢰목록.hwpx";
const TABLE_PARA: usize = 4;
const NEXT_PARA: usize = 5;
/// 첫 칸(0,0) 문단의 원본 글. 본문 XML 에 한 번만 나온다.
const EDITED_CELL_TEXT: &str = "<hp:t>연번</hp:t>";
/// Hanji 가 칸 글을 고친 뒤처럼 줄바꿈으로 행을 키우는 글.
const GROWN_CELL_TEXT: &str = "<hp:t>연번 (담당 rev.)</hp:t>";

fn rewrite_section(source: &[u8], edit: impl Fn(&str) -> String) -> Vec<u8> {
    let mut input = zip::ZipArchive::new(Cursor::new(source)).expect("HWPX zip");
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut entry = input.by_index(i).expect("zip entry");
        let mut data = Vec::new();
        entry.read_to_end(&mut data).expect("read entry");
        let name = entry.name().expect("entry name").to_owned();
        if name == "Contents/section0.xml" {
            let xml = String::from_utf8(data).expect("UTF-8 section");
            let edited = edit(&xml);
            assert_ne!(edited, xml, "section XML was not edited");
            data = edited.into_bytes();
        }
        output
            .start_file(
                name,
                zip::write::SimpleFileOptions::default().compression_method(entry.compression()),
            )
            .expect("start entry");
        output.write_all(&data).expect("write entry");
    }
    output.finish().expect("finish zip").into_inner()
}

/// `xml[start..end]` 에서 `<hp:linesegarray>…</hp:linesegarray>` 를 모두 지운다.
fn drop_linesegs(xml: &str, start: usize, end: usize) -> String {
    const OPEN: &str = "<hp:linesegarray>";
    const CLOSE: &str = "</hp:linesegarray>";
    let mut region = &xml[start..end];
    let mut kept = String::with_capacity(region.len());
    while let Some(open) = region.find(OPEN) {
        let close = region[open..].find(CLOSE).expect("closed linesegarray") + open;
        kept.push_str(&region[..open]);
        region = &region[close + CLOSE.len()..];
    }
    kept.push_str(region);
    format!("{}{}{}", &xml[..start], kept, &xml[end..])
}

/// 첫 칸 문단(원본 글 "연번")의 바이트 범위.
fn edited_cell_paragraph(xml: &str) -> (usize, usize) {
    assert_eq!(
        xml.matches(EDITED_CELL_TEXT).count(),
        1,
        "the edited cell text is unique in the section"
    );
    let text = xml.find(EDITED_CELL_TEXT).unwrap();
    let start = xml[..text].rfind("<hp:p ").expect("cell paragraph start");
    let end = xml[text..].find("</hp:p>").expect("cell paragraph end") + text;
    let paragraph = &xml[start..end];
    assert_eq!(
        paragraph.matches("<hp:linesegarray>").count(),
        1,
        "the source cell paragraph has stored lines"
    );
    (start, end)
}

/// 첫 칸을 품은 표 전체의 바이트 범위.
fn edited_table(xml: &str) -> (usize, usize) {
    let text = xml.find(EDITED_CELL_TEXT).unwrap();
    let start = xml[..text].rfind("<hp:tbl ").expect("table start");
    let end = xml[text..].find("</hp:tbl>").expect("table end") + text;
    (start, end)
}

/// 고친 칸 문단만 저장 줄을 잃는 혼합 편집(Hanji 와 같다). `text` 가 있으면 글도 바꾼다.
fn mixed_edit(xml: &str, text: Option<&str>) -> String {
    let (start, end) = edited_cell_paragraph(xml);
    let dropped = drop_linesegs(xml, start, end);
    match text {
        Some(text) => dropped.replacen(EDITED_CELL_TEXT, text, 1),
        None => dropped,
    }
}

/// 같은 글 편집에 표의 모든 칸 문단 저장 줄을 지운 대조군.
fn all_cells_reflowed(xml: &str) -> String {
    let (start, end) = edited_table(xml);
    drop_linesegs(xml, start, end).replacen(EDITED_CELL_TEXT, GROWN_CELL_TEXT, 1)
}

#[derive(Debug)]
struct Flow {
    pages: u32,
    table_top: f64,
    table_bottom: f64,
    next_top: f64,
    last_line_bottom: f64,
    body_top: f64,
    used_height: f64,
    overlaps: usize,
}

fn walk<'a>(node: &'a RenderNode, in_table: bool, out: &mut Vec<(&'a RenderNode, bool)>) {
    out.push((node, in_table));
    let nested = in_table || matches!(node.node_type, RenderNodeType::Table(_));
    for child in &node.children {
        walk(child, nested, out);
    }
}

fn flow(label: &str, bytes: &[u8]) -> Flow {
    let core = DocumentCore::from_bytes(bytes).unwrap_or_else(|e| panic!("{label}: {e:?}"));
    let tree = core.build_page_render_tree(0).expect("page 1");
    let overlaps = core.take_table_overlaps().len();
    let mut nodes = Vec::new();
    walk(&tree.root, false, &mut nodes);
    let table = nodes
        .iter()
        .find_map(|(node, in_table)| match &node.node_type {
            RenderNodeType::Table(t) if !in_table && t.para_index == Some(TABLE_PARA) => {
                Some(node.bbox)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{label}: table pi={TABLE_PARA} on page 1"));
    let body_lines: Vec<_> = nodes
        .iter()
        .filter_map(|(node, in_table)| match &node.node_type {
            RenderNodeType::TextLine(line) if !in_table => Some((line.para_index, node.bbox)),
            _ => None,
        })
        .collect();
    let next_top = body_lines
        .iter()
        .filter(|(para, _)| *para == Some(NEXT_PARA))
        .map(|(_, bbox)| bbox.y)
        .fold(f64::INFINITY, f64::min);
    assert!(
        next_top.is_finite(),
        "{label}: paragraph pi={NEXT_PARA} on page 1"
    );
    let last_line_bottom = body_lines
        .iter()
        .map(|(_, bbox)| bbox.y + bbox.height)
        .chain([table.y + table.height])
        .fold(f64::NEG_INFINITY, f64::max);
    let pages = core.dump_page_items_json(Some(0));
    let page = &pages.as_array().expect("pages")[0];
    let body_top = page["bodyArea"]["y"].as_f64().expect("body top");
    let used_height = page["columns"][0]["usedHeight"]
        .as_f64()
        .expect("column used height");
    Flow {
        pages: core.page_count(),
        table_top: table.y,
        table_bottom: table.y + table.height,
        next_top,
        last_line_bottom,
        body_top,
        used_height,
        overlaps,
    }
}

#[test]
fn mixed_stored_and_reflowed_tac_cells_reserve_the_painted_table() {
    let source = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE)).expect("sample");
    let original = flow("original", &source);
    let mixed = flow(
        "mixed",
        &rewrite_section(&source, |xml| mixed_edit(xml, Some(GROWN_CELL_TEXT))),
    );
    let reflowed = flow(
        "all reflowed",
        &rewrite_section(&source, all_cells_reflowed),
    );
    let unchanged_text = flow(
        "mixed, row not grown",
        &rewrite_section(&source, |xml| mixed_edit(xml, None)),
    );

    // 전제: 고친 칸의 재조판으로 표가 원본(선언) 높이보다 실제로 자랐다.
    let original_height = original.table_bottom - original.table_top;
    let mixed_height = mixed.table_bottom - mixed.table_top;
    assert!(
        mixed_height > original_height + 5.0,
        "the edited cell grows its row: table {mixed_height:.2}px vs original {original_height:.2}px"
    );
    assert_eq!(
        mixed.pages, original.pages,
        "the grown table stays on page 1"
    );

    assert_eq!(mixed.overlaps, 0, "no table overlap on page 1: {mixed:?}");
    assert!(
        mixed.next_top + 0.5 >= mixed.table_bottom,
        "paragraph after the table starts at {:.2}, above the table bottom {:.2}",
        mixed.next_top,
        mixed.table_bottom
    );
    // 조판 예약(단 사용 높이)이 paint 한 내용을 덮어야 뒤 개체·쪽 나눔이 같은 위치를 쓴다.
    assert!(
        mixed.body_top + mixed.used_height + 0.5 >= mixed.last_line_bottom,
        "typeset reserves {:.2}px but paint draws down to {:.2}px below the body top",
        mixed.used_height,
        mixed.last_line_bottom - mixed.body_top
    );
    // 저장 칸이 섞여 있어도 자란 재조판 행은 모든 칸을 재조판한 표와 같은 흐름을 만든다.
    assert!(
        (mixed_height - (reflowed.table_bottom - reflowed.table_top)).abs() <= 0.5,
        "mixed and fully reflowed tables paint alike: {mixed:?} / {reflowed:?}"
    );
    assert!(
        (mixed.next_top - reflowed.next_top).abs() <= 0.5
            && (mixed.used_height - reflowed.used_height).abs() <= 0.5,
        "mixed table flows like the fully reflowed one: next {:.2}/{:.2}, used {:.2}/{:.2}",
        mixed.next_top,
        reflowed.next_top,
        mixed.used_height,
        reflowed.used_height
    );

    // 반례: 저장 줄만 지우고 행이 자라지 않으면 저장 줄을 계속 따른다(원본과 같은 배치).
    for (what, got, want) in [
        ("table top", unchanged_text.table_top, original.table_top),
        (
            "table bottom",
            unchanged_text.table_bottom,
            original.table_bottom,
        ),
        ("next paragraph", unchanged_text.next_top, original.next_top),
        (
            "used height",
            unchanged_text.used_height,
            original.used_height,
        ),
    ] {
        assert!(
            (got - want).abs() <= 0.01,
            "row that does not grow keeps the stored flow: {what} {got:.2} vs {want:.2}"
        );
    }
    assert_eq!(unchanged_text.overlaps, 0);
}
