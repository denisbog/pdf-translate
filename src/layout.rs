//! Page layout: the column geometry of a page and the text regions inside it.
//!
//! Columns are found from the page's lines (their left margins and extents), the same way the
//! reading order is; paragraphs are then assigned to a column by where their box sits. A run of
//! consecutive paragraphs in one reading-order slot is a *region* — the block a reader sees as
//! "the text in this column", and the place where a sentence carries on into the next column or
//! the next page.
//!
//! This is what the debug overlay draws, and what tells a selection that a paragraph sits at a
//! column top, so a sentence cut at the previous column's bottom is joined to it.

use crate::paragraphs::{self, Paragraph};
use crate::pdf::PageText;

/// One column of a page: its horizontal extent and the vertical extent of the text in it.
#[derive(Clone, Debug, Default)]
pub struct Column {
    pub x0: f32,
    pub x1: f32,
    pub top: f32,
    pub bottom: f32,
}

/// A run of consecutive paragraphs that sit in one reading-order slot.
#[derive(Clone, Debug)]
pub struct Region {
    /// The column the region belongs to; `None` for text that reaches across columns (a
    /// headline or a caption spanning the page).
    pub column: Option<usize>,
    /// The union of the region's paragraph boxes, in page view space (points, y down).
    pub rect: [f32; 4],
    /// The paragraphs of the page in this region (`start..end`, end exclusive).
    pub paragraphs: std::ops::Range<usize>,
    /// Whether the region opens its column: nothing of that column comes before it on the page.
    pub opens_column: bool,
}

/// The column geometry of a page and its text regions, in reading order.
#[derive(Clone, Debug, Default)]
pub struct PageLayout {
    pub columns: Vec<Column>,
    pub regions: Vec<Region>,
}

impl PageLayout {
    /// The region a paragraph belongs to.
    pub fn region_of(&self, paragraph: usize) -> Option<&Region> {
        self.regions.iter().find(|region| region.paragraphs.contains(&paragraph))
    }

    /// Whether `paragraph` is the first paragraph of a column on this page — the place a
    /// sentence from the previous column or the previous page would carry on.
    pub fn opens_column(&self, paragraph: usize) -> bool {
        self.regions.iter().any(|region| region.opens_column && region.paragraphs.start == paragraph)
    }
}

/// Work out the columns and regions of a page from its text layer and its paragraphs.
///
/// The columns are the ones [`paragraphs::page_columns`] found for the page's lines, so the
/// line reader and the paragraph reader share one column model.
pub fn analyze(page: &PageText, paragraphs: &[Paragraph]) -> PageLayout {
    let columns = paragraphs::page_columns(page);
    analyze_with(paragraphs, &columns)
}

fn analyze_with(paragraphs: &[Paragraph], columns: &[[f32; 2]]) -> PageLayout {
    let mut layout = PageLayout {
        columns: columns.iter().map(|[x0, x1]| Column { x0: *x0, x1: *x1, top: f32::INFINITY, bottom: f32::NEG_INFINITY }).collect(),
        regions: Vec::new(),
    };
    // Consecutive paragraphs in the same slot are one region.
    let mut current: Option<Region> = None;
    for (index, paragraph) in paragraphs.iter().enumerate() {
        let column = paragraphs::column_of_rect(paragraph.rect, columns);
        match &mut current {
            Some(region) if region.column == column => {
                union(&mut region.rect, &paragraph.rect);
                region.paragraphs.end = index + 1;
            }
            _ => {
                if let Some(region) = current.take() {
                    layout.regions.push(region);
                }
                current = Some(Region { column, rect: paragraph.rect, paragraphs: index..index + 1, opens_column: false });
            }
        }
    }
    if let Some(region) = current {
        layout.regions.push(region);
    }
    // A region opens its column when nothing of that column comes before it on the page.
    let mut seen = vec![false; layout.columns.len()];
    for region in &mut layout.regions {
        if let Some(column) = region.column {
            if !seen[column] {
                seen[column] = true;
                region.opens_column = true;
            }
        }
    }
    // The vertical extent of a column is the union of its regions.
    for index in 0..layout.regions.len() {
        let Some(column) = layout.regions[index].column else { continue };
        let rect = layout.regions[index].rect;
        layout.columns[column].top = layout.columns[column].top.min(rect[1]);
        layout.columns[column].bottom = layout.columns[column].bottom.max(rect[3]);
    }
    for column in &mut layout.columns {
        if !column.top.is_finite() {
            column.top = 0.0;
            column.bottom = 0.0;
        }
    }
    layout
}

fn union(a: &mut [f32; 4], b: &[f32; 4]) {
    a[0] = a[0].min(b[0]);
    a[1] = a[1].min(b[1]);
    a[2] = a[2].max(b[2]);
    a[3] = a[3].max(b[3]);
}

/// One page's loaded text, for the sentence walk below: its paragraphs and their layout.
/// `None` when that page's text layer has not loaded, which ends the walk at that page.
pub type LoadedPage<'a> = Option<(&'a [Paragraph], &'a PageLayout)>;

fn loaded<'a>(pages: &[LoadedPage<'a>], index: usize) -> Option<(&'a [Paragraph], &'a PageLayout)> {
    pages.get(index).copied().flatten()
}

/// The first body paragraph of a page that sits in a column region — a teaser box spanning
/// the columns at the page's edge is not where a sentence from the previous page carries on.
fn first_body(paragraphs: &[Paragraph], layout: &PageLayout) -> Option<usize> {
    (0..paragraphs.len()).find(|&index| {
        paragraphs[index].is_body() && layout.region_of(index).is_some_and(|region| region.column.is_some())
    })
}

/// The last body paragraph of a page in a column region (see [`first_body`]).
fn last_body(paragraphs: &[Paragraph], layout: &PageLayout) -> Option<usize> {
    (0..paragraphs.len()).rev().find(|&index| {
        paragraphs[index].is_body() && layout.region_of(index).is_some_and(|region| region.column.is_some())
    })
}
/// Which paragraphs of a page sit at the top of a column block, as `spans_filtered` wants them:
/// the first *body* paragraph of each region in a column. A column split by an article
/// separator (a spanning headline) into two regions has a column top at each region, since a
/// sentence cut at the previous column's bottom carries on there. A kicker or headline at a
/// region's start is not the place a sentence carries on — the first body paragraph below it is.
fn boundaries(paragraphs: &[Paragraph], layout: &PageLayout) -> Vec<bool> {
    let mut out = vec![false; paragraphs.len()];
    for region in &layout.regions {
        if region.column.is_some() {
            for index in region.paragraphs.clone() {
                if paragraphs.get(index).is_some_and(Paragraph::is_body) {
                    out[index] = true;
                    break;
                }
            }
        }
    }
    out
}

/// Which paragraphs of a page are article separators, as `spans_filtered` wants them: a
/// headline-sized display line whose region spans the columns (no single column owns it). A
/// sentence run never crosses one — the text below a spanning headline is another article, not
/// the tail of the sentence above. A pull quote inside a column is not spanning, so it is still
/// stepped over like a caption.
fn separators(paragraphs: &[Paragraph], layout: &PageLayout) -> Vec<bool> {
    let body = paragraphs::body_size(paragraphs);
    (0..paragraphs.len())
        .map(|index| {
            paragraphs[index].kind == paragraphs::Kind::Display
                && paragraphs[index].size > body * 1.5
                && layout.region_of(index).is_some_and(|region| region.column.is_none())
        })
        .collect()
}

/// Whether the paragraph sits at the top edge of its column — the place a sentence from the
/// previous page carries on. A paragraph mid-column (a caption or figure above it) is not a
/// page-top continuation.
fn at_column_top(paragraphs: &[Paragraph], layout: &PageLayout, index: usize) -> bool {
    let Some(column) = layout.region_of(index).and_then(|region| region.column) else {
        return false;
    };
    let paragraph = &paragraphs[index];
    paragraph.rect[1] <= layout.columns[column].top + paragraph.size * 3.0
}

/// Whether the paragraph sits at the bottom edge of its column — the place a sentence cut at
/// the page's bottom ends. A paragraph mid-column (a caption or figure below it) is not a
/// page-bottom cut.
fn at_column_bottom(paragraphs: &[Paragraph], layout: &PageLayout, index: usize) -> bool {
    let Some(column) = layout.region_of(index).and_then(|region| region.column) else {
        return false;
    };
    let paragraph = &paragraphs[index];
    paragraph.rect[3] >= layout.columns[column].bottom - paragraph.size * 3.0
}

/// A run is capped so a pathological page (a whole column without a sentence stopper) cannot
/// swallow the document; the cap is generous next to any real sentence.
const MAX_RUN: usize = 256;

/// The sentence a paragraph belongs to: the run of `(page, paragraph index)` pairs in reading
/// order, from the paragraph that opens it to the one that closes it, across column and page
/// boundaries.
///
/// Only body text carries a sentence. Page furniture is dropped before this and a caption, a
/// pull quote or a figure between two body fragments of one sentence is stepped over, so a
/// figure never cuts a sentence in two.
///
/// Within a page a step onto a column top uses the permissive rule (a name that begins with a
/// capital may carry the sentence on), but a spanning headline (an article separator) between
/// two paragraphs breaks the run outright. Across a page break the text must read on by itself —
/// a lower-case open or a comma, dash or colon — because a capital at the top of a new page is
/// usually the deck of the next article, not the tail of this one; the paragraphs at the break
/// must also sit at their columns' geometric edges (a page-bottom cut, a page-top continuation).
/// Every step also respects the [`paragraphs::JoinOptions`] signals: a sentence stopper closes
/// the run, a font change or (within a page) extra leading between the paragraphs breaks it.
pub fn sentence_run(pages: &[LoadedPage<'_>], page: usize, index: usize) -> Vec<(usize, usize)> {
    let Some((paragraphs, layout)) = loaded(pages, page) else { return vec![(page, index)] };
    if index >= paragraphs.len() {
        return vec![(page, index)];
    }
    // Within the page: only body text carries the sentence, so a caption or a line of display
    // type between two body fragments of one sentence does not break the run. A step onto a
    // column top allows a capital to continue the sentence, as the column before was cut.
    let mask = paragraphs::body_mask(paragraphs);
    if !mask.get(index).copied().unwrap_or(false) {
        // A caption or a line of display type is a run of its own.
        return vec![(page, index)];
    }
    let separator = separators(paragraphs, layout);
    let (start, end) = paragraphs::spans_filtered(paragraphs, &mask, &boundaries(paragraphs, layout), &separator, paragraphs::JoinOptions::default())[index];
    let mut run: Vec<(usize, usize)> = (start..=end).filter(|slot| mask[*slot]).map(|index| (page, index)).collect();
    // Backwards across the page break: only when the run opens this page's body text, at the top
    // of a column, and the previous page's run closes at its column's bottom edge.
    while run.len() < MAX_RUN {
        let &(first_page, first_index) = run.first().unwrap();
        if first_page == 0 {
            break;
        }
        let Some((first_paragraphs, first_layout)) = loaded(pages, first_page) else { break };
        if first_body(first_paragraphs, first_layout) != Some(first_index) || !at_column_top(first_paragraphs, first_layout, first_index) {
            break;
        }
        let previous_page = first_page - 1;
        let Some((previous_paragraphs, previous_layout)) = loaded(pages, previous_page) else { break };
        let Some(previous_index) = last_body(previous_paragraphs, previous_layout) else { break };
        if !at_column_bottom(previous_paragraphs, previous_layout, previous_index) {
            break;
        }
        if !paragraphs::continues_across_page(&previous_paragraphs[previous_index], &first_paragraphs[first_index], paragraphs::JoinOptions::default()) {
            break;
        }
        let previous_mask = paragraphs::body_mask(previous_paragraphs);
        let previous_separator = separators(previous_paragraphs, previous_layout);
        let (previous_start, _) = paragraphs::spans_filtered(previous_paragraphs, &previous_mask, &boundaries(previous_paragraphs, previous_layout), &previous_separator, paragraphs::JoinOptions::default())[previous_index];
        let addition: Vec<(usize, usize)> = (previous_start..=previous_index).filter(|slot| previous_mask[*slot]).map(|index| (previous_page, index)).collect();
        run.splice(0..0, addition);
    }
    // Forwards across the page break: only when the run closes this page's body text, at the
    // bottom of a column, and the next page's run opens at its column's top edge.
    while run.len() < MAX_RUN {
        let &(last_page, last_index) = run.last().unwrap();
        let Some((last_paragraphs, last_layout)) = loaded(pages, last_page) else { break };
        if last_body(last_paragraphs, last_layout) != Some(last_index) || !at_column_bottom(last_paragraphs, last_layout, last_index) {
            break;
        }
        let next_page = last_page + 1;
        let Some((next_paragraphs, next_layout)) = loaded(pages, next_page) else { break };
        let Some(next_index) = first_body(next_paragraphs, next_layout) else { break };
        if !at_column_top(next_paragraphs, next_layout, next_index) {
            break;
        }
        if !paragraphs::continues_across_page(&last_paragraphs[last_index], &next_paragraphs[next_index], paragraphs::JoinOptions::default()) {
            break;
        }
        let next_mask = paragraphs::body_mask(next_paragraphs);
        let next_separator = separators(next_paragraphs, next_layout);
        let (_, next_end) = paragraphs::spans_filtered(next_paragraphs, &next_mask, &boundaries(next_paragraphs, next_layout), &next_separator, paragraphs::JoinOptions::default())[next_index];
        let addition: Vec<(usize, usize)> = (next_index..=next_end).filter(|slot| next_mask[*slot]).map(|index| (next_page, index)).collect();
        run.extend(addition);
    }
    run
}

/// Why the sentence walk does not cross from `page` to `page + 1`: `None` when it does (or when
/// either page's text is not loaded), otherwise the signal that stopped it. For the `--layout`
/// diagnostics.
pub fn page_break_reason(pages: &[LoadedPage<'_>], page: usize) -> Option<paragraphs::JoinBreak> {
    let (paragraphs, layout) = loaded(pages, page)?;
    let last_index = last_body(paragraphs, layout)?;
    if !at_column_bottom(paragraphs, layout, last_index) {
        return Some(paragraphs::JoinBreak::Text);
    }
    let (next_paragraphs, next_layout) = loaded(pages, page + 1)?;
    let next_index = first_body(next_paragraphs, next_layout)?;
    if !at_column_top(next_paragraphs, next_layout, next_index) {
        return Some(paragraphs::JoinBreak::Text);
    }
    paragraphs::continues_across_page_reason(&paragraphs[last_index], &next_paragraphs[next_index], paragraphs::JoinOptions::default()).err()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paragraph(rect: [f32; 4]) -> Paragraph {
        Paragraph { text: "text".to_string(), rect, size: 10.0, line_spacing: 1.35, lines: Vec::new(), kind: crate::paragraphs::Kind::Body }
    }

    #[test]
    fn paragraphs_in_one_column_are_one_region() {
        let paragraphs = vec![paragraph([40.0, 100.0, 200.0, 110.0]), paragraph([40.0, 120.0, 200.0, 130.0]), paragraph([220.0, 100.0, 380.0, 110.0])];
        let layout = analyze_with(&paragraphs, &[[40.0, 200.0], [220.0, 380.0]]);
        assert_eq!(layout.regions.len(), 2);
        assert_eq!(layout.regions[0].column, Some(0));
        assert_eq!(layout.regions[0].paragraphs, 0..2);
        assert!(layout.regions[0].opens_column);
        assert_eq!(layout.regions[1].column, Some(1));
        assert!(layout.opens_column(2));
        assert!(!layout.opens_column(1));
    }

    #[test]
    fn a_column_top_is_its_first_body_paragraph_not_a_kicker() {
        // A kicker sits at the top of the column, the body below it: the column top where a
        // sentence from the previous column carries on is the first *body* paragraph.
        let kicker = Paragraph { text: "KICKER".to_string(), rect: [40.0, 68.0, 120.0, 78.0], size: 10.0, line_spacing: 1.35, lines: Vec::new(), kind: crate::paragraphs::Kind::Display };
        let body = |y: f32| Paragraph { text: "text".to_string(), rect: [40.0, y, 200.0, y + 10.0], size: 9.2, line_spacing: 1.14, lines: Vec::new(), kind: crate::paragraphs::Kind::Body };
        let paragraphs = vec![kicker, body(351.9), body(435.9)];
        let layout = analyze_with(&paragraphs, &[[40.0, 200.0]]);
        assert_eq!(boundaries(&paragraphs, &layout), vec![false, true, false]);
    }

    #[test]
    fn a_sentence_cut_at_a_column_bottom_continues_at_the_next_columns_body_top() {
        let paragraph = |text: &str, rect: [f32; 4]| Paragraph { text: text.to_string(), rect, size: 9.2, line_spacing: 1.14, lines: Vec::new(), kind: crate::paragraphs::Kind::Body };
        // Column 1 ends mid-sentence; column 2's first body paragraph (a kicker region sits
        // above it) opens with a capital: at a column top the permissive rule applies.
        let first = vec![paragraph("Ich nehme mir dann pro", [35.6, 645.9, 163.3, 718.1])];
        let first_layout = analyze_with(&first, &[[35.6, 163.3]]);
        let kicker = || Paragraph { text: "RUBRIK".to_string(), rect: [173.8, 68.1, 260.0, 78.1], size: 10.0, line_spacing: 1.35, lines: Vec::new(), kind: crate::paragraphs::Kind::Display };
        // Same page, two columns: the run walks within one page across the column top.
        let both = vec![paragraph("Ich nehme mir dann pro", [35.6, 645.9, 163.3, 718.1]), kicker(), paragraph("Person rund 15 Minuten. Beim letzten Mal.", [173.8, 351.9, 301.4, 476.6])];
        let both_layout = analyze_with(&both, &[[35.6, 163.3], [173.8, 301.4]]);
        let pages = [Some((both.as_slice(), &both_layout))];
        assert_eq!(sentence_run(&pages, 0, 0), vec![(0, 0), (0, 2)]);
        assert_eq!(sentence_run(&pages, 0, 2), vec![(0, 0), (0, 2)]);
    }

    #[test]
    fn a_column_split_by_a_headline_has_a_column_top_at_each_region() {
        // Column 3's text is split by a spanning headline into two regions; a sentence cut at
        // column 2's bottom carries on at the lower region's top, so that paragraph is a
        // column top too.
        let kicker = || Paragraph { text: "K".to_string(), rect: [404.1, 68.4, 460.0, 78.4], size: 10.0, line_spacing: 1.35, lines: Vec::new(), kind: crate::paragraphs::Kind::Display };
        let body = |text: &str, rect: [f32; 4]| Paragraph { text: text.to_string(), rect, size: 9.2, line_spacing: 1.14, lines: Vec::new(), kind: crate::paragraphs::Kind::Body };
        let headline = Paragraph { text: "Headline".to_string(), rect: [35.5, 381.3, 310.3, 406.3], size: 25.0, line_spacing: 1.35, lines: Vec::new(), kind: crate::paragraphs::Kind::Display };
        let paragraphs = vec![
            body("upper col3 text.", [404.1, 100.0, 577.0, 130.0]),
            headline,
            body("col1 body.", [35.5, 509.4, 209.4, 560.0]),
            body("col2 bottom ends with damit", [220.0, 719.4, 392.0, 760.1]),
            body("Jeder weitere Fehler.", [404.1, 414.9, 577.9, 450.0]),
        ];
        let columns = [[35.5, 207.6], [220.0, 391.9], [404.1, 576.1]];
        let layout = analyze_with(&paragraphs, &columns);
        let b = boundaries(&paragraphs, &layout);
        assert!(b[3], "col2 bottom is a column top: {b:?}");
        assert!(b[4], "the lower col3 region's first body paragraph is a column top too: {b:?}");
        let pages = [Some((paragraphs.as_slice(), &layout))];
        assert_eq!(sentence_run(&pages, 0, 3), vec![(0, 3), (0, 4)]);
    }

    #[test]
    fn a_spanning_teaser_at_the_page_end_does_not_block_the_page_break() {
        // The article's last body paragraph ends mid-word; a teaser box spanning the columns
        // sits after it in reading order. The run must still cross the page break.
        let paragraph = |text: &str, rect: [f32; 4], size: f32, kind| Paragraph { text: text.to_string(), rect, size, line_spacing: 1.14, lines: Vec::new(), kind };
        let first = vec![
            paragraph("Dabei hatte Klingbeil zum Amtsantritt ... zum »Investitionsminister«: Statt nur das Geld zusammenzuhalten, sol-", [404.1, 708.9, 576.8, 760.1], 9.2, crate::paragraphs::Kind::Body),
            paragraph("Regierung Hier ein paar Nullen vergessen", [35.5, 443.1, 379.2, 466.1], 10.0, crate::paragraphs::Kind::Body),
        ];
        let first_layout = analyze_with(&first, &[[35.5, 207.6], [220.0, 391.9], [404.1, 576.1]]);
        // The teaser spans both columns, so it is a spanning region after the article body.
        assert!(first_layout.region_of(1).is_some_and(|region| region.column.is_none()));
        let second = vec![paragraph("len die Beamten im Finanzministerium aktiv den Abfluss verplanter Mittel voranbringen. Intern betonte Klingbeil mehrfach.", [27.1, 68.4, 200.9, 141.9], 9.2, crate::paragraphs::Kind::Body)];
        let second_layout = analyze_with(&second, &[[27.1, 200.9]]);
        let pages = [Some((first.as_slice(), &first_layout)), Some((second.as_slice(), &second_layout))];
        assert_eq!(sentence_run(&pages, 0, 0), vec![(0, 0), (1, 0)]);
    }

    #[test]
    fn a_box_across_two_columns_is_a_spanning_region() {
        let paragraphs = vec![paragraph([40.0, 100.0, 200.0, 110.0]), paragraph([40.0, 120.0, 380.0, 130.0]), paragraph([40.0, 140.0, 200.0, 150.0])];
        let layout = analyze_with(&paragraphs, &[[40.0, 200.0], [220.0, 380.0]]);
        assert_eq!(layout.regions.len(), 3);
        assert_eq!(layout.regions[1].column, None);
        assert_eq!(layout.regions[1].paragraphs, 1..2);
    }

    #[test]
    fn a_run_steps_over_display_text_without_taking_it() {
        let text = |text: &str, kind: crate::paragraphs::Kind| Paragraph { text: text.to_string(), rect: [40.0, 0.0, 200.0, 10.0], size: 9.0, line_spacing: 1.35, lines: Vec::new(), kind };
        let paragraphs = vec![text("the sentence is cut here", crate::paragraphs::Kind::Body), text("Sven Jaax", crate::paragraphs::Kind::Display), text("and carries on", crate::paragraphs::Kind::Body)];
        let layout = analyze_with(&paragraphs, &[[40.0, 200.0]]);
        let pages = [Some((paragraphs.as_slice(), &layout))];
        // The body fragments of the sentence are joined, and the display line between them is
        // not part of the run (so it is never translated with the sentence).
        assert_eq!(sentence_run(&pages, 0, 0), vec![(0, 0), (0, 2)]);
        assert_eq!(sentence_run(&pages, 0, 1), vec![(0, 1)]);
    }

    #[test]
    fn a_new_article_on_the_next_page_is_not_joined() {
        let paragraph = |text: &str, kind, size: f32| Paragraph { text: text.to_string(), rect: [40.0, 0.0, 200.0, 10.0], size, line_spacing: 1.35, lines: Vec::new(), kind };
        let first = vec![paragraph("the interview stops here and", crate::paragraphs::Kind::Body, 9.0)];
        let layout = analyze_with(&first, &[[40.0, 200.0]]);
        // The next page opens a new article with a big headline and a larger deck: not a
        // continuation, even though the previous sentence stops mid-way.
        let article = vec![
            paragraph("Weidel macht den Siegmund", crate::paragraphs::Kind::Display, 20.0),
            paragraph("Sicherheit Wie der Wiener", crate::paragraphs::Kind::Body, 10.5),
        ];
        let article_layout = analyze_with(&article, &[[40.0, 200.0]]);
        let pages = [Some((first.as_slice(), &layout)), Some((article.as_slice(), &article_layout))];
        assert_eq!(sentence_run(&pages, 0, 0), vec![(0, 0)]);
        // A lower-case opening on the next page is the tail of the same sentence.
        let tail = vec![paragraph("and carries on here.", crate::paragraphs::Kind::Body, 9.0)];
        let tail_layout = analyze_with(&tail, &[[40.0, 200.0]]);
        let pages = [Some((first.as_slice(), &layout)), Some((tail.as_slice(), &tail_layout))];
        assert_eq!(sentence_run(&pages, 0, 0), vec![(0, 0), (1, 0)]);
        // A German noun in capitals, at the same size, carries the sentence on.
        let noun = vec![paragraph("Ecken verbandelt sein soll.", crate::paragraphs::Kind::Body, 9.0)];
        let noun_layout = analyze_with(&noun, &[[40.0, 200.0]]);
        let pages = [Some((first.as_slice(), &layout)), Some((noun.as_slice(), &noun_layout))];
        assert_eq!(sentence_run(&pages, 0, 0), vec![(0, 0), (1, 0)]);
    }

    #[test]
    fn a_hyphenated_compound_broken_over_a_page_is_one_run() {
        let paragraph = |text: &str, kind, size: f32| Paragraph { text: text.to_string(), rect: [40.0, 0.0, 200.0, 10.0], size, line_spacing: 1.35, lines: Vec::new(), kind };
        // "…geplantes Mega-" at the bottom of one page, "Rechenzentrum im Ort." at the top of the
        // next: the capital after the hyphen is a compound, and the sentence carries on.
        let first = vec![paragraph("Nun streitet die Gemeinde über ein geplantes Mega-", crate::paragraphs::Kind::Body, 9.0)];
        let layout = analyze_with(&first, &[[40.0, 200.0]]);
        let tail = vec![paragraph("Rechenzentrum im Ort. Das Projekt macht viele wütend.", crate::paragraphs::Kind::Body, 9.0)];
        let tail_layout = analyze_with(&tail, &[[40.0, 200.0]]);
        let pages = [Some((first.as_slice(), &layout)), Some((tail.as_slice(), &tail_layout))];
        assert_eq!(sentence_run(&pages, 0, 0), vec![(0, 0), (1, 0)]);
        assert_eq!(sentence_run(&pages, 1, 0), vec![(0, 0), (1, 0)]);
    }

    #[test]
    fn a_spanning_headline_between_two_body_fragments_breaks_the_run() {
        // Column 1 is split by a spanning headline into two regions; the upper fragment ends
        // mid-sentence and the lower one starts with a capital at the same size. Without the
        // separator rule the column-top step would glue them; a spanning headline means the
        // text below it is another article.
        let body = |text: &str, rect: [f32; 4]| Paragraph { text: text.to_string(), rect, size: 9.2, line_spacing: 1.14, lines: Vec::new(), kind: crate::paragraphs::Kind::Body };
        let headline = Paragraph { text: "Headline".to_string(), rect: [40.0, 120.0, 380.0, 145.0], size: 25.0, line_spacing: 1.35, lines: Vec::new(), kind: crate::paragraphs::Kind::Display };
        let paragraphs = vec![
            body("the sentence is cut", [40.0, 100.0, 200.0, 110.0]),
            headline,
            body("New Article Starts Here.", [40.0, 160.0, 200.0, 170.0]),
        ];
        let columns = [[40.0, 200.0], [220.0, 380.0]];
        let layout = analyze_with(&paragraphs, &columns);
        assert!(separators(&paragraphs, &layout)[1]);
        let pages = [Some((paragraphs.as_slice(), &layout))];
        assert_eq!(sentence_run(&pages, 0, 0), vec![(0, 0)]);
        assert_eq!(sentence_run(&pages, 0, 2), vec![(0, 2)]);
    }

    #[test]
    fn a_page_break_is_not_taken_when_the_last_body_is_mid_column() {
        // The article's last body paragraph sits above a figure caption at the column's bottom:
        // not a page-bottom cut, so the sentence does not carry onto the next page even though
        // the text reads on.
        let paragraph = |text: &str, rect: [f32; 4], size: f32, kind| Paragraph { text: text.to_string(), rect, size, line_spacing: 1.14, lines: Vec::new(), kind };
        let first = vec![
            paragraph("the sentence is cut", [40.0, 100.0, 200.0, 110.0], 9.2, crate::paragraphs::Kind::Body),
            paragraph("A caption under the figure.", [40.0, 120.0, 200.0, 150.0], 8.0, crate::paragraphs::Kind::Caption),
        ];
        let first_layout = analyze_with(&first, &[[40.0, 200.0]]);
        assert_eq!(last_body(&first, &first_layout), Some(0));
        assert!(!at_column_bottom(&first, &first_layout, 0));
        let second = vec![paragraph("and carries on here.", [40.0, 100.0, 200.0, 110.0], 9.2, crate::paragraphs::Kind::Body)];
        let second_layout = analyze_with(&second, &[[40.0, 200.0]]);
        let pages = [Some((first.as_slice(), &first_layout)), Some((second.as_slice(), &second_layout))];
        assert_eq!(sentence_run(&pages, 0, 0), vec![(0, 0)]);
        assert_eq!(page_break_reason(&pages, 0), Some(crate::paragraphs::JoinBreak::Text));
        // With the caption gone, the same text is a page-bottom cut and the run crosses.
        let first = vec![paragraph("the sentence is cut", [40.0, 100.0, 200.0, 110.0], 9.2, crate::paragraphs::Kind::Body)];
        let first_layout = analyze_with(&first, &[[40.0, 200.0]]);
        let pages = [Some((first.as_slice(), &first_layout)), Some((second.as_slice(), &second_layout))];
        assert_eq!(sentence_run(&pages, 0, 0), vec![(0, 0), (1, 0)]);
        assert_eq!(page_break_reason(&pages, 0), None);
    }
}
