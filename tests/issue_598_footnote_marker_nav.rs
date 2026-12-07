//! 각주 탐색은 현재 마커의 문단·제어 소속과 커서 단위를 검증한다.
//! 실제 배치는 한컴 PDF 대비 Native/fresh WASM 전쪽 Visual Sweep으로 확인하며,
//! 이 검사는 절대 픽셀 좌표를 새 기대값으로 고정하지 않는다.

use std::path::Path;

use rhwp::renderer::render_tree::RenderNodeType;
use rhwp::wasm_api::HwpDocument;

#[test]
fn tac_tables_keep_stored_top_spacing_at_section_start_and_forced_page_break() {
    use rhwp::document_core::DocumentCore;
    use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

    fn first_table(node: &RenderNode) -> Option<&RenderNode> {
        if matches!(node.node_type, RenderNodeType::Table(_)) {
            return Some(node);
        }
        node.children.iter().find_map(first_table)
    }

    // The source's first LINE_SEG vertpos is 1500 HWPUNIT, or 20 px at 96 DPI.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/footnote-01.hwp");
    let original = std::fs::read(path).expect("read sample");
    let mut forced = rhwp::parser::parse_document(&original).expect("parse source");
    forced.sections[0].paragraphs[0].column_type = rhwp::model::paragraph::ColumnBreakType::Page;
    forced.sections[0]
        .paragraphs
        .insert(0, rhwp::model::paragraph::Paragraph::default());
    let forced_bytes = rhwp::serializer::hwpx::serialize_hwpx(&forced).expect("serialize probe");
    for (bytes, page) in [(&original, 0), (&forced_bytes, 1)] {
        let core = DocumentCore::from_bytes(bytes).expect("parse sample");
        let tree = core.build_page_render_tree(page).expect("render page");
        let body = tree
            .root
            .children
            .iter()
            .find(|node| matches!(node.node_type, RenderNodeType::Body { .. }))
            .expect("body");
        let table = first_table(body).expect("first TAC table");
        assert!(
            table.bbox.y - body.bbox.y >= 19.9,
            "page {page}: table={} body={}, expected at least 20 px of source spacing",
            table.bbox.y,
            body.bbox.y
        );
    }
}

#[test]
fn explicit_page_tac_saved_origin_is_painted_once() {
    // Paragraph 11 of footnote-01 opens page 2 with an explicit page break and a
    // 1x3 TAC title table whose saved first LINE_SEG vpos (1500 HU, 20 px) equals
    // its own spacing before. Upstream's #7203 column-top path paints that origin
    // for HWP5 and HWPX; the fork's HWPX hook reserves it in the typeset fit only.
    // Relations checked: the HWPX table starts exactly one saved origin (plus its
    // outer top margin) below the column top, and at the same y as the HWP5 render
    // of the same source; the following body line keeps the saved ladder distance.
    // Adding the origin in `layout_table_item` as well moved it 20 px lower.
    use rhwp::document_core::DocumentCore;
    use rhwp::model::control::Control;
    use rhwp::renderer::render_tree::RenderNode;

    const TITLE_PARA: usize = 11;
    const BODY_PARA: usize = 13;
    const PAGE: u32 = 1;

    fn first<'a>(
        node: &'a RenderNode,
        pred: &dyn Fn(&RenderNode) -> bool,
    ) -> Option<&'a RenderNode> {
        if pred(node) {
            return Some(node);
        }
        node.children.iter().find_map(|child| first(child, pred))
    }
    let px = |hu: i64| hu as f64 * 96.0 / 7200.0;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let measure = |rel: &str| {
        let bytes = std::fs::read(root.join(rel)).expect("read sample");
        let core = DocumentCore::from_bytes(&bytes).expect("parse sample");
        assert_eq!(core.page_count(), 6, "{rel}: Hancom Print page count");
        let title = &core.document().sections[0].paragraphs[TITLE_PARA];
        assert!(
            matches!(
                title.column_type,
                rhwp::model::paragraph::ColumnBreakType::Page
            ),
            "{rel}: title paragraph opens page 2 with an explicit page break"
        );
        let outer_top = match title.controls.as_slice() {
            [Control::Table(table)] if table.common.treat_as_char => table.outer_margin_top,
            _ => panic!("{rel}: title paragraph holds one TAC table"),
        };
        let vpos = title.line_segs[0].vertical_pos;
        assert!(vpos > 0, "{rel}: saved line origin is the contract input");
        let tree = core.build_page_render_tree(PAGE).expect("page 2");
        let table = first(&tree.root, &|node| {
            matches!(&node.node_type, RenderNodeType::Table(t)
                if t.para_index == Some(TITLE_PARA) && t.cell_context.is_none())
        })
        .expect("title table on page 2")
        .bbox
        .y;
        let column = first(&tree.root, &|node| {
            matches!(node.node_type, RenderNodeType::Column(_))
        })
        .expect("column")
        .bbox
        .y;
        let body = first(&tree.root, &|node| {
            matches!(&node.node_type, RenderNodeType::TextLine(line)
                if line.para_index == Some(BODY_PARA) && line.line_index == Some(0))
        })
        .expect("body line after the title table")
        .bbox
        .y;
        let once = px(i64::from(vpos)) + px(i64::from(outer_top));
        assert!(
            (table - column - once).abs() <= 1.0,
            "{rel}: table starts {:.2}px below the column top; saved origin once is {once:.2}px",
            table - column
        );
        (table, body)
    };
    let (hwp_table, hwp_body) = measure("samples/footnote-01.hwp");
    let (hwpx_table, hwpx_body) = measure("samples/hwpx/footnote-01.hwpx");
    assert!(
        (hwpx_table - hwp_table).abs() <= 1.0 && (hwpx_body - hwp_body).abs() <= 1.0,
        "HWPX and HWP5 place the same source alike: table {hwpx_table:.2}/{hwp_table:.2}, \
         body {hwpx_body:.2}/{hwp_body:.2}"
    );
}

#[test]
fn forced_page_tac_spacing_comes_from_the_saved_line_origin() {
    use rhwp::document_core::DocumentCore;
    use rhwp::renderer::render_tree::RenderNode;

    fn first_table(node: &RenderNode) -> Option<&RenderNode> {
        if matches!(node.node_type, RenderNodeType::Table(_)) {
            return Some(node);
        }
        node.children.iter().find_map(first_table)
    }

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/footnote-01.hwp");
    let original = std::fs::read(path).expect("read source");
    let mut forced = rhwp::parser::parse_document(&original).expect("parse source");
    forced.sections[0].paragraphs[0].column_type = rhwp::model::paragraph::ColumnBreakType::Page;
    forced.sections[0]
        .paragraphs
        .insert(0, rhwp::model::paragraph::Paragraph::default());
    let saved_vpos = forced.sections[0].paragraphs[1].line_segs[0].vertical_pos;
    assert!(saved_vpos > 0, "source has a saved line origin");
    let saved_bytes = rhwp::serializer::hwpx::serialize_hwpx(&forced).expect("serialize saved");
    // Zero vpos is normalized into a reconstructed ladder by the loader. Keep
    // both probes on the valid saved-origin path to isolate source spacing.
    let reduced_vpos = saved_vpos / 2;
    assert!(reduced_vpos > 0);
    forced.sections[0].paragraphs[1].line_segs[0].vertical_pos = reduced_vpos;
    let reduced_bytes = rhwp::serializer::hwpx::serialize_hwpx(&forced).expect("serialize reduced");

    let table_top = |bytes: &[u8], expected_vpos: i32| {
        let core = DocumentCore::from_bytes(bytes).expect("parse probe");
        assert_eq!(
            core.page_count(),
            7,
            "forced page remains owned exactly once"
        );
        let tree = core.build_page_render_tree(1).expect("forced page");
        assert_eq!(
            core.document().sections[0].paragraphs[1].line_segs[0].vertical_pos,
            expected_vpos,
            "probe retains its valid source line origin"
        );
        first_table(&tree.root).expect("TAC table").bbox.y
    };
    let delta = table_top(&saved_bytes, saved_vpos) - table_top(&reduced_bytes, reduced_vpos);
    let source_origin_px = f64::from(saved_vpos - reduced_vpos) / 75.0;
    assert!(
        (delta - source_origin_px).abs() < 0.5,
        "saved origin is consumed once; full paragraph spacing is not substituted: \
         delta={delta}, source={source_origin_px}"
    );
}

fn json_number(json: &str, key: &str) -> f64 {
    let pattern = format!("\"{}\":", key);
    let start = json.find(&pattern).expect("json key not found") + pattern.len();
    let rest = &json[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(rest.len());
    rest[..end].parse::<f64>().expect("json number parse")
}

fn body_marker_center(doc: &HwpDocument, para_index: usize, number: u16) -> (f64, f64) {
    let tree = doc.build_page_render_tree(0).expect("본문 마커의 첫 쪽");
    let mut pending = vec![&tree.root];
    let mut markers = Vec::new();
    while let Some(node) = pending.pop() {
        if let RenderNodeType::FootnoteMarker(marker) = &node.node_type {
            if marker.section_index == 0
                && marker.para_index == para_index
                && marker.control_index == 0
                && marker.number == number
            {
                markers.push(node.bbox);
            }
        }
        pending.extend(node.children.iter());
    }
    assert_eq!(
        markers.len(),
        1,
        "마커의 쪽·문단·제어·번호 소속과 누락/중복"
    );
    let rect = markers[0];
    assert!(rect.width > 0.0 && rect.height > 0.0, "가시 마커 상자");
    (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

fn body_paragraph_text_on_page(doc: &HwpDocument, page: u32, para_index: usize) -> String {
    let tree = doc.build_page_render_tree(page).expect("본문 문단의 쪽");
    let mut pending = vec![&tree.root];
    let mut text = String::new();
    while let Some(node) = pending.pop() {
        if matches!(node.node_type, RenderNodeType::TableCell(_)) {
            continue;
        }
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if run.section_index == Some(0) && run.para_index == Some(para_index) {
                text.push_str(&run.text);
            }
        }
        pending.extend(node.children.iter().rev());
    }
    text
}

#[test]
fn issue_598_body_footnote_marker_has_hit_and_cursor_unit() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/footnote-01.hwp");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {}", path.display(), e));
    let doc = HwpDocument::from_bytes(&bytes).expect("parse footnote-01.hwp");

    assert_eq!(doc.get_control_text_positions(0, 3), "[7]");
    assert_eq!(doc.page_count(), 6, "한컴 PDF와 같은 쪽 소속");
    assert_eq!(
        body_paragraph_text_on_page(&doc, 2, 23),
        "설계도의 데이터를 다운로드하고 자체제작으로 조립",
        "3쪽 첫 줄 소속"
    );
    assert!(
        !body_paragraph_text_on_page(&doc, 1, 23).contains("설계도의"),
        "3쪽 첫 줄을 2쪽에도 중복 배치하지 않는다"
    );

    let (x, y) = body_marker_center(&doc, 3, 1);
    let hit = doc
        .hit_test_body_footnote_marker_native(0, x, y)
        .expect("hit body footnote marker");
    assert!(hit.contains("\"hit\":true"), "hit json: {hit}");
    assert!(hit.contains("\"sectionIndex\":0"), "hit json: {hit}");
    assert!(hit.contains("\"paragraphIndex\":3"), "hit json: {hit}");
    assert!(hit.contains("\"controlIndex\":0"), "hit json: {hit}");
    assert!(hit.contains("\"footnoteIndex\":0"), "hit json: {hit}");

    let marker_left = doc
        .get_cursor_rect_native(0, 3, 7)
        .expect("marker left rect");
    let marker_right = doc
        .get_cursor_rect_native(0, 3, 8)
        .expect("marker right rect");
    let left_x = json_number(&marker_left, "x");
    let right_x = json_number(&marker_right, "x");
    assert!(
        right_x > left_x,
        "marker right caret should be after left caret: left={marker_left}, right={marker_right}"
    );

    let next = doc.navigate_next_editable_wasm(0, 3, 7, 1, "[]");
    assert!(next.contains("\"charOffset\":8"), "next json: {next}");
    let prev = doc.navigate_next_editable_wasm(0, 3, 8, -1, "[]");
    assert!(prev.contains("\"charOffset\":7"), "prev json: {prev}");
}

#[test]
fn issue_598_second_body_footnote_marker_has_same_cursor_unit() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/footnote-01.hwp");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {}", path.display(), e));
    let doc = HwpDocument::from_bytes(&bytes).expect("parse footnote-01.hwp");

    assert_eq!(doc.get_control_text_positions(0, 7), "[6]");

    let (x, y) = body_marker_center(&doc, 7, 2);
    let hit = doc
        .hit_test_body_footnote_marker_native(0, x, y)
        .expect("hit second body footnote marker");
    assert!(hit.contains("\"hit\":true"), "hit json: {hit}");
    assert!(hit.contains("\"paragraphIndex\":7"), "hit json: {hit}");
    assert!(hit.contains("\"controlIndex\":0"), "hit json: {hit}");
    assert!(hit.contains("\"footnoteIndex\":1"), "hit json: {hit}");

    let next = doc.navigate_next_editable_wasm(0, 7, 6, 1, "[]");
    assert!(next.contains("\"charOffset\":7"), "next json: {next}");
    let prev = doc.navigate_next_editable_wasm(0, 7, 7, -1, "[]");
    assert!(prev.contains("\"charOffset\":6"), "prev json: {prev}");

    let marker_left = doc
        .get_cursor_rect_native(0, 7, 6)
        .expect("second marker left rect");
    let marker_right = doc
        .get_cursor_rect_native(0, 7, 7)
        .expect("second marker right rect");
    let left_x = json_number(&marker_left, "x");
    let right_x = json_number(&marker_right, "x");
    assert!(
        right_x > left_x,
        "second marker right caret should be after left caret: left={marker_left}, right={marker_right}"
    );
}

#[test]
fn endnote_marker_can_be_found_and_deleted_like_footnote() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/endnote-01.hwp");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {}", path.display(), e));
    let mut doc = HwpDocument::from_bytes(&bytes).expect("parse endnote-01.hwp");

    // 구역0·문단3·제어0의 미주 마커는 문자 위치7에 있다.
    let forward = doc
        .get_footnote_at_cursor_native(0, 3, 7, "forward")
        .expect("find endnote after cursor");
    assert!(forward.contains("\"hit\":true"), "forward json: {forward}");
    assert!(
        forward.contains("\"controlIndex\":0"),
        "forward json: {forward}"
    );

    let deleted = doc
        .delete_footnote_native(0, 3, 0)
        .expect("delete endnote control");
    assert!(deleted.contains("\"ok\":true"), "deleted json: {deleted}");
}

#[test]
fn issue_598_body_footnote_marker_can_be_found_and_deleted_from_cursor() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/footnote-01.hwp");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {}", path.display(), e));
    let mut doc = HwpDocument::from_bytes(&bytes).expect("parse footnote-01.hwp");

    let (old_x, old_y) = body_marker_center(&doc, 3, 1);

    let backward = doc
        .get_footnote_at_cursor_native(0, 3, 8, "backward")
        .expect("find footnote before cursor");
    assert!(
        backward.contains("\"hit\":true"),
        "backward json: {backward}"
    );
    assert!(
        backward.contains("\"controlIndex\":0"),
        "backward json: {backward}"
    );
    assert!(
        backward.contains("\"charOffset\":7"),
        "backward json: {backward}"
    );
    assert!(
        backward.contains("\"footnoteNumber\":1"),
        "backward json: {backward}"
    );

    let forward = doc
        .get_footnote_at_cursor_native(0, 3, 7, "forward")
        .expect("find footnote after cursor");
    assert!(forward.contains("\"hit\":true"), "forward json: {forward}");
    assert!(
        forward.contains("\"controlIndex\":0"),
        "forward json: {forward}"
    );
    assert!(
        forward.contains("\"charOffset\":7"),
        "forward json: {forward}"
    );

    let deleted = doc
        .delete_footnote_native(0, 3, 0)
        .expect("delete first body footnote");
    assert!(deleted.contains("\"ok\":true"), "deleted json: {deleted}");
    assert!(
        deleted.contains("\"charOffset\":7"),
        "deleted json: {deleted}"
    );
    assert!(
        deleted.contains("\"deletedNumber\":1"),
        "deleted json: {deleted}"
    );

    assert_eq!(doc.get_control_text_positions(0, 3), "[]");

    let missed = doc
        .get_footnote_at_cursor_native(0, 3, 8, "backward")
        .expect("deleted footnote should not be found");
    assert_eq!(missed, "{\"hit\":false}");

    let old_marker_hit = doc
        .hit_test_body_footnote_marker_native(0, old_x, old_y)
        .expect("hit old marker position after delete");
    assert_eq!(old_marker_hit, "{\"hit\":false}");

    let second_info = doc
        .get_footnote_info_native(0, 7, 0)
        .expect("remaining footnote info");
    assert!(
        second_info.contains("\"number\":1"),
        "second info json: {second_info}"
    );
}

#[test]
fn issue_598_backspace_before_marker_keeps_marker_anchor_and_undo_restores_it() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/footnote-01.hwp");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {}", path.display(), e));
    let mut doc = HwpDocument::from_bytes(&bytes).expect("parse footnote-01.hwp");

    assert_eq!(doc.get_control_text_positions(0, 3), "[7]");
    assert_eq!(
        doc.get_text_range_native(0, 3, 6, 2)
            .expect("text around marker"),
        "체와"
    );

    doc.delete_text_native(0, 3, 6, 1)
        .expect("delete text before footnote marker");
    assert_eq!(
        doc.get_control_text_positions(0, 3),
        "[6]",
        "footnote marker should stay between remaining previous text and following text"
    );
    assert_eq!(
        doc.get_text_range_native(0, 3, 5, 2)
            .expect("text around marker after delete"),
        "액와"
    );

    doc.insert_text_native(0, 3, 6, "체")
        .expect("undo-like insert before footnote marker");
    assert_eq!(
        doc.get_control_text_positions(0, 3),
        "[7]",
        "undo-like insert should restore original footnote marker anchor"
    );
    assert_eq!(
        doc.get_text_range_native(0, 3, 6, 2)
            .expect("text around marker after restore"),
        "체와"
    );
}
