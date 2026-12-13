//! Reading-order paragraphs taken from a page's text layer.
//!
//! The text layer (`crate::pdf::text`) already groups glyphs into lines in reading order (columns are
//! handled for us). A paragraph is a run of consecutive lines that belong together:
//! same type size, normal leading, and no indentation change. The paragraph keeps its
//! box in page view space (points, y down), its type size and its line spacing, so the
//! translation can be shown in the paragraph's own format.
//!
//! A sentence that runs past a paragraph break — a column break, a page break — is put back
//! together by [`spans`], so the unit a reader picks and the model translates is the sentence,
//! not the fragment.

use crate::pdf::PageText;

/// One line of a paragraph: its text and its box in view space.
#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    /// `[x0, y0, x1, y1]` in page view space (points, y down).
    pub rect: [f32; 4],
    /// Font cache key of the line's first and last glyph: a change of font (weight, family)
    /// across a line boundary is a run-in label such as an interview's "Fian:".
    pub font_start: u128,
    pub font_end: u128,
}

impl Line {
    pub fn height(&self) -> f32 {
        (self.rect[3] - self.rect[1]).max(0.1)
    }
}

/// What a paragraph is, as the reader and the layout see it. Only body text carries an
/// article's sentences; a display line, a caption or page furniture may sit between two body
/// paragraphs of the same sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Article text.
    Body,
    /// Display type: a heading, a pull quote, a drop cap.
    Display,
    /// A figure or photo caption.
    Caption,
}

/// A paragraph of the document: the unit a translation is requested for.
#[derive(Clone, Debug)]
pub struct Paragraph {
    pub text: String,
    /// `[x0, y0, x1, y1]` in page view space (points, y down).
    pub rect: [f32; 4],
    /// Type size in points (the line box height).
    pub size: f32,
    /// Baseline step divided by the type size (1.0 = solid setting, 1.4 = normal text).
    pub line_spacing: f32,
    pub lines: Vec<Line>,
    /// Body text, display type, a caption or page furniture.
    pub kind: Kind,
}

impl Paragraph {
    /// Whether this is article text (the only text a sentence is built from).
    pub fn is_body(&self) -> bool {
        self.kind == Kind::Body
    }
}

/// Whitespace-normalised text, so re-extraction with different line breaks still matches.
/// Soft hyphens (the hyphenation marks the layout inserts at line breaks) are dropped, so a
/// word hyphenated in one extraction and not in another still hashes the same.
pub fn normalized(text: &str) -> String {
    text.split_whitespace().filter(|word| !word.chars().all(|c| c == '\u{00AD}')).map(|word| word.replace('\u{00AD}', "")).collect::<Vec<_>>().join(" ")
}

/// FNV-1a 64 of the normalised text, as hex. Stable across runs and toolchains.
pub fn content_key(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in normalized(text).as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Lines of the page with their text and boxes.
///
/// The text layer folds glyphs into lines, but on a page with several columns it can fold two
/// columns into one line when the gutter is narrow. Each line is therefore split again at
/// gaps too wide to be a word space (a column gutter), and at jumps back to the left (the
/// next column of a folded line).
fn lines_of(page: &PageText) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut start = 0usize;
    for i in 1..=page.glyphs.len() {
        let boundary = i == page.glyphs.len() || page.line_of.get(i) != page.line_of.get(start);
        if !boundary {
            continue;
        }
        if i > start {
            push_line_pieces(page, start, i, &mut lines);
        }
        start = i;
    }
    lines
}

/// Split one `line_of` run wherever the glyphs leave a column gutter.
fn push_line_pieces(page: &PageText, start: usize, end: usize, out: &mut Vec<Line>) {
    let mut piece = start;
    for i in (start + 1)..end {
        let previous = &page.glyphs[i - 1];
        let glyph = &page.glyphs[i];
        let height = (previous.rect[3] - previous.rect[1]).max(glyph.rect[3] - glyph.rect[1]).max(0.1);
        let gap = glyph.rect[0] - previous.rect[2];
        // A wide forward gap is a gutter between columns; a large jump backwards is the
        // next column of a line the layout folded together (RTL advances are far smaller).
        let gutter = gap > (height * 0.8).max(4.5);
        let jump_back = previous.rect[0] - glyph.rect[0] > height * 3.0;
        if gutter || jump_back {
            push_piece(page, piece, i, out);
            piece = i;
        }
    }
    push_piece(page, piece, end, out);
}

fn push_piece(page: &PageText, start: usize, end: usize, out: &mut Vec<Line>) {
    if start >= end {
        return;
    }
    let mut rect = page.glyphs[start].rect;
    let mut text = String::new();
    for i in start..end {
        let glyph = &page.glyphs[i];
        rect[0] = rect[0].min(glyph.rect[0]);
        rect[1] = rect[1].min(glyph.rect[1]);
        rect[2] = rect[2].max(glyph.rect[2]);
        rect[3] = rect[3].max(glyph.rect[3]);
        if i > start && page.space_before.get(i).copied().unwrap_or(false) && !text.ends_with(' ') {
            text.push(' ');
        }
        text.push_str(&glyph.text);
    }
    if !text.trim().is_empty() {
        out.push(Line { text, rect, font_start: page.glyphs[start].font, font_end: page.glyphs[end - 1].font });
    }
}

/// A page number or a stray numeral: not worth a translation.
fn is_furniture(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.chars().count() > 8 {
        return false;
    }
    trimmed.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '.' || c == '/' || c == ' ')
}

/// Whether a line is set sideways: a tall, narrow strip of Latin text (a rotated photo credit).
/// A vertical CJK column has the same shape but is real text, so it is not matched.
fn is_rotated(line: &Line) -> bool {
    let width = line.rect[2] - line.rect[0];
    let height = line.rect[3] - line.rect[1];
    height > width * 3.0 && height > 30.0 && !line.text.chars().any(|c| matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0x20000..=0x3134F))
}

/// The page's usual distance between two wrapped lines, in points: a paragraph break (and
/// the space under a subheading) is a gap clearly wider than this.
fn typical_gap(lines: &[Line]) -> f32 {
    let mut gaps: Vec<f32> = Vec::new();
    for pair in lines.windows(2) {
        let (first, second) = (&pair[0], &pair[1]);
        let overlap = first.rect[2].min(second.rect[2]) - first.rect[0].max(second.rect[0]);
        if overlap > (first.rect[2] - first.rect[0]).min(second.rect[2] - second.rect[0]) * 0.3 {
            let gap = second.rect[1] - first.rect[3];
            if gap >= 0.0 && gap < (first.height() + second.height()) * 1.5 {
                gaps.push(gap);
            }
        }
    }
    if gaps.is_empty() {
        return 2.0;
    }
    gaps.sort_by(f32::total_cmp);
    gaps[gaps.len() / 2]
}

/// Whether `line` starts a new paragraph after the lines collected in `current`.
fn starts_new_paragraph(current: &[Line], line: &Line, typical: f32) -> bool {
    let Some(prev) = current.last() else {
        return true;
    };
    let (ph, lh) = (prev.height(), line.height());
    if !(ph > 0.0 && lh > 0.0) {
        return true;
    }
    // The paragraph's left edge is its *median* line start, not the minimum: a sidebar box
    // inset from the column has a ragged left edge (every line jitters), and the minimum would
    // read that jitter as a first-line indent and split the box line by line.
    let mut lefts: Vec<f32> = current.iter().map(|l| l.rect[0]).collect();
    lefts.sort_by(f32::total_cmp);
    let para_left = lefts[(lefts.len() - 1) / 2];
    let para_right = current.iter().map(|l| l.rect[2]).fold(f32::NEG_INFINITY, f32::max);
    // Two lines on the same visual line, the second continuing to the right, are one line split
    // in two (a bold run-in heading, or a line cut at a wide gap). The two must be set at the
    // same size: a rotated photo credit is a tall, narrow line *beside* a body line and must not
    // swallow it. The forward gap must stay within a couple of line heights, though: a line that
    // starts far to the right is the next column of a folded baseline (a gutter), not a
    // continuation of this line.
    if lh * 2.0 >= ph && ph * 2.0 >= lh && (line.rect[1] - prev.rect[1]).abs() <= lh.min(ph) * 0.5 && line.rect[0] >= prev.rect[2] - lh && line.rect[0] - prev.rect[2] <= lh.min(ph) * 2.0 {
        return false;
    }
    // Text wrapped beside a drop cap: the previous line is much taller than this one (it
    // carries the cap) but still a wide text line. A narrow, tall box is instead rotated
    // text (a photo credit) and must not swallow the line beside it.
    if ph > lh * 1.6 && prev.rect[2] - prev.rect[0] > ph && line.rect[1] < prev.rect[3] - lh * 0.4 && line.rect[1] > prev.rect[1] - ph {
        return false;
    }
    // A line ending on a sentence stopper closes its paragraph — but only when the font changes
    // across the boundary: an interview's answer starts with a bold run-in ("… gestört?" /
    // "Fian: …"), while a body paragraph's next sentence after a line-end full stop is set in
    // the same font and stays in the paragraph.
    if ends_sentence(&prev.text) && prev.font_end != line.font_start {
        return true;
    }
    // Extra leading between lines (a paragraph break, not a wrapped line). A small tolerance
    // keeps a block set a hair looser than the page's median leading from breaking apart — a
    // sidebar box inset from the column is set slightly looser than the body and must stay one
    // paragraph.
    let gap = line.rect[1] - prev.rect[3];
    // A line far above the one before it is a jump to another column or block, never a wrapped
    // line (the reading order goes top to bottom within a column).
    if gap < -(ph.max(lh)) {
        return true;
    }
    if gap > (typical * 2.0).max(ph * 0.3) {
        return true;
    }
    // A change of type size (a heading, a caption).
    if (lh - ph).abs() > ph * 0.28 {
        return true;
    }
    // The previous line was the short last line of a paragraph. The next line may start
    // flush left, or with a first-line indent of any size up to a line height (the indent
    // rule below covers the larger ones), so both conditions together break the paragraph.
    if prev.rect[2] < para_right - lh * 2.0 && line.rect[0] <= para_left + lh * 1.0 {
        return true;
    }
    // A first-line indent (a paragraph set without extra leading), or a line pulled out to
    // the left (a new column or list).
    if line.rect[0] > para_left + lh {
        return true;
    }
    // A line pulled out to the left of the paragraph's edge starts a new one (a new column,
    // a list). Not while the paragraph is just its indented first line: the body's first
    // line then correctly sits to the left of that indent. The tolerance covers the ragged
    // left edge of an inset box.
    if current.len() >= 2 && line.rect[0] < para_left - lh * 1.5 {
        return true;
    }
    // No horizontal overlap with the paragraph at all.
    let overlap = line.rect[2].min(para_right) - line.rect[0].max(para_left);
    overlap <= 0.0
}

/// Append `piece` to `out` the way two lines or paragraphs of one sentence are joined: a word
/// broken over the break is put back together, a hyphenated compound broken at the break keeps
/// its hyphen, and anything else is separated by a space.
///
/// A lower-case after a trailing hyphen is the second half of a broken word ("wengis-" /
/// "tens" → "wengistens"); an upper-case one is a compound whose parts are capitalised anyway
/// ("Mega-" / "Rechenzentrum" → "Mega-Rechenzentrum"), so the hyphen stays and no space is
/// added.
/// The hyphen characters the text layer can emit at a line break: the ASCII hyphen, the
/// U+2010/U+2011 hyphens, and — in this document — the soft hyphen U+00AD, which the layout
/// inserts wherever a word is broken at the end of a line.
fn is_hyphen(c: char) -> bool {
    matches!(c, '-' | '‐' | '‑' | '\u{2012}' | '\u{00AD}')
}

/// Whether `out` ends on a hyphen.
fn ends_with_hyphen(out: &str) -> bool {
    out.chars().last().is_some_and(is_hyphen)
}

fn join_piece(out: &mut String, piece: &str) {
    match piece.chars().next() {
        Some(c) if c.is_lowercase() && ends_with_hyphen(out) => {
            out.pop();
        }
        // A capital after a hyphen is a compound broken at the break ("Mega-" /
        // "Rechenzentrum"): keep the hyphen, no space. A soft hyphen is a pure hyphenation
        // mark, so it is normalised to a plain hyphen.
        Some(_) if ends_with_hyphen(out) => {
            if out.ends_with('\u{00AD}') {
                out.pop();
                out.push('-');
            }
        }
        _ => out.push(' '),
    }
    out.push_str(piece);
}

/// Soft hyphens are hyphenation marks, not text: inside the text a soft hyphen before a
/// lower-case letter vanishes ("Be­wegung" → "Bewegung") and before a capital it is a real
/// compound hyphen ("Anti­Establishment" → "Anti-Establishment"). A trailing soft hyphen is
/// kept, so the next line or paragraph can still tell a broken word from a split compound.
fn clean_soft_hyphens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{00AD}' && chars.peek().is_some() {
            if chars.peek().is_some_and(|next| next.is_uppercase()) {
                out.push('-');
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn join_lines(lines: &[Line]) -> String {
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let piece = line.text.trim();
        if i > 0 {
            join_piece(&mut out, piece);
        } else {
            out.push_str(piece);
        }
    }
    clean_soft_hyphens(&out)
}

fn to_paragraph(lines: Vec<Line>) -> Option<Paragraph> {
    let text = join_lines(&lines);
    if text.trim().chars().count() < 2 {
        return None;
    }
    let mut rect = lines[0].rect;
    for line in &lines[1..] {
        rect[0] = rect[0].min(line.rect[0]);
        rect[1] = rect[1].min(line.rect[1]);
        rect[2] = rect[2].max(line.rect[2]);
        rect[3] = rect[3].max(line.rect[3]);
    }
    let size = {
        let mut heights: Vec<f32> = lines.iter().map(Line::height).collect();
        heights.sort_by(f32::total_cmp);
        heights[heights.len() / 2]
    };
    // Baseline step (line box top to line box top) over the type size.
    let line_spacing = if lines.len() >= 2 {
        let step = (lines[lines.len() - 1].rect[1] - lines[0].rect[1]) / (lines.len() - 1) as f32;
        (step / size).clamp(1.0, 2.5)
    } else {
        1.35
    };
    Some(Paragraph { text, rect, size, line_spacing, lines, kind: Kind::Body })
}

fn column_root(parent: &mut [usize], mut index: usize) -> usize {
    while parent[index] != index {
        parent[index] = parent[parent[index]];
        index = parent[index];
    }
    index
}

/// The columns of a page, as their horizontal extents, left to right.
///
/// Column margins are the x positions where many lines start. Lines are grouped by their
/// nearest margin, and groups whose extents overlap (an indented block, a paragraph that
/// starts further in) are merged, so only genuinely side-by-side columns survive. Groups
/// with only a line or two — a marginal note, vertical text — are dropped and their lines
/// fall back to the nearest column.
fn detect_columns(lines: &[Line]) -> Vec<[f32; 2]> {
    if lines.is_empty() {
        return Vec::new();
    }
    // Frequent left edges.
    let mut starts: Vec<f32> = lines.iter().map(|line| line.rect[0]).collect();
    starts.sort_by(f32::total_cmp);
    let mut lefts: Vec<f32> = Vec::new();
    let mut counts: Vec<usize> = Vec::new();
    let mut index = 0;
    while index < starts.len() {
        let begin = index;
        while index < starts.len() && starts[index] - starts[begin] <= 3.0 {
            index += 1;
        }
        lefts.push(starts[begin..index].iter().sum::<f32>() / (index - begin) as f32);
        counts.push(index - begin);
    }
    let min_count = ((lines.len() as f32) * 0.05).ceil().max(2.0) as usize;
    let mut margins: Vec<f32> = Vec::new();
    let mut slot_counts: Vec<usize> = Vec::new();
    for (x, count) in lefts.iter().zip(&counts) {
        if *count >= min_count {
            margins.push(*x);
            slot_counts.push(*count);
        }
    }
    if margins.is_empty() {
        margins.push(starts[0]);
        slot_counts.push(lines.len());
    }

    let nearest = |line: &Line| -> usize {
        let mut best = 0;
        let mut best_distance = f32::INFINITY;
        for (slot, x) in margins.iter().enumerate() {
            let distance = (line.rect[0] - x).abs();
            if distance < best_distance {
                best_distance = distance;
                best = slot;
            }
        }
        best
    };

    // The extent of a column is its *typical* line, not the widest one: a caption or a
    // credit line that reaches across two columns must not stretch the column it starts
    // in (it would then swallow the next column's body lines).
    let slots = margins.len();
    let mut starts_per_slot: Vec<Vec<f32>> = vec![Vec::new(); slots];
    let mut ends_per_slot: Vec<Vec<f32>> = vec![Vec::new(); slots];
    for line in lines {
        let slot = nearest(line);
        starts_per_slot[slot].push(line.rect[0]);
        ends_per_slot[slot].push(line.rect[2]);
    }
    let mut range: Vec<[f32; 2]> = vec![[f32::INFINITY, f32::NEG_INFINITY]; slots];
    for slot in 0..slots {
        if starts_per_slot[slot].is_empty() {
            continue;
        }
        starts_per_slot[slot].sort_by(f32::total_cmp);
        ends_per_slot[slot].sort_by(f32::total_cmp);
        range[slot] = [starts_per_slot[slot][starts_per_slot[slot].len() / 2], ends_per_slot[slot][ends_per_slot[slot].len() / 2]];
    }
    let mut parent: Vec<usize> = (0..slots).collect();
    for a in 0..slots {
        for b in (a + 1)..slots {
            if !range[a][0].is_finite() || !range[b][0].is_finite() {
                continue;
            }
            let overlap = range[a][1].min(range[b][1]) - range[a][0].max(range[b][0]);
            let narrow = (range[a][1] - range[a][0]).min(range[b][1] - range[b][0]);
            if narrow > 0.0 && overlap > narrow * 0.5 {
                let (root_a, root_b) = (column_root(&mut parent, a), column_root(&mut parent, b));
                if root_a != root_b {
                    parent[root_a] = root_b;
                }
            }
        }
    }

    let mut merged: Vec<[f32; 2]> = Vec::new();
    let mut merged_count: Vec<usize> = Vec::new();
    let mut which: Vec<usize> = vec![usize::MAX; slots];
    for slot in 0..slots {
        if !range[slot][0].is_finite() {
            continue;
        }
        let root = column_root(&mut parent, slot);
        if which[root] == usize::MAX {
            which[root] = merged.len();
            merged.push([f32::INFINITY, f32::NEG_INFINITY]);
            merged_count.push(0);
        }
        let target = which[root];
        merged[target][0] = merged[target][0].min(range[slot][0]);
        merged[target][1] = merged[target][1].max(range[slot][1]);
        merged_count[target] += slot_counts[slot];
    }

    // A column needs more than a line or two to be a column.
    let strong: Vec<[f32; 2]> = merged.iter().zip(&merged_count).filter(|(_, count)| **count >= 3).map(|(range, _)| *range).collect();
    let mut columns = if strong.is_empty() { merged } else { strong };
    columns.sort_by(|a, b| a[0].total_cmp(&b[0]));
    columns
}

/// The column a box belongs to, or `None` when it reaches across two columns (a heading or an
/// image caption spanning the page).
pub fn column_of_rect(rect: [f32; 4], columns: &[[f32; 2]]) -> Option<usize> {
    let mut covered = 0;
    for column in columns {
        let overlap = rect[2].min(column[1]) - rect[0].max(column[0]);
        let width = (column[1] - column[0]).max(1.0);
        if overlap > width * 0.3 {
            covered += 1;
        }
    }
    if covered >= 2 {
        return None;
    }
    let mut best = 0;
    let mut best_distance = f32::INFINITY;
    for (slot, column) in columns.iter().enumerate() {
        let distance = (rect[0] - column[0]).abs();
        if distance < best_distance {
            best_distance = distance;
            best = slot;
        }
    }
    Some(best)
}

/// The column a line belongs to.
fn assign_column(line: &Line, columns: &[[f32; 2]]) -> Option<usize> {
    column_of_rect(line.rect, columns)
}

/// Whether a line's box reaches into a column at all.
fn line_overlaps_column(line: &Line, column: &[f32; 2]) -> bool {
    line.rect[2].min(column[1]) - line.rect[0].max(column[0]) > 0.0
}

/// Reading order for a page's lines. The text layer groups glyphs into lines but, on a page
/// whose columns were folded into one block, it emits them baseline by baseline (left,
/// right, left, right…), which would fuse two columns into a single paragraph.
///
/// Lines are read top to bottom within a column, left to right across columns. Only article
/// separators split the page into bands: a headline-sized line (a headline, a pull quote — also
/// one whose box reaches into two columns, since headlines are often indented) starts a new
/// block below it in every column, so two stacked articles never interleave. A spanning line in
/// the top band of the page opens the page the same way. Caption-sized spanning lines (figure
/// captions, credits) do not split bands.
pub fn order_lines(lines: Vec<Line>) -> Vec<Line> {
    let count = lines.len();
    if count < 4 {
        return lines;
    }
    let columns = detect_columns(&lines);
    if columns.len() < 2 {
        let mut out = lines;
        out.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]).then(a.rect[0].total_cmp(&b.rect[0])));
        return out;
    }
    let column_of: Vec<Option<usize>> = lines.iter().map(|line| assign_column(line, &columns)).collect();
    let separator: Vec<bool> = column_of.iter().map(Option::is_none).collect();
    let spanning: Vec<usize> = (0..count).filter(|index| separator[*index]).collect();

    // A line set in headline type (much taller than the page's usual line) starts a new block:
    // two stacked articles must not interleave column by column, so a headline pushes every
    // line below it into a later band — even in columns its box does not cover (a headline is
    // often indented, so its box can sit mostly in one column). A caption-sized spanning line
    // only separates the columns its box actually covers, so a column beside a figure caption
    // keeps flowing.
    let mut heights: Vec<f32> = lines.iter().map(Line::height).collect();
    heights.sort_by(f32::total_cmp);
    let typical_height = heights[heights.len() / 2].max(0.1);
    let headline = |index: usize| lines[index].height() > typical_height * 1.5;
    let covers_two = |index: usize| columns.iter().filter(|column| line_overlaps_column(&lines[index], column)).count() >= 2;
    // A rotated credit is a tall, narrow strip in a gutter — headline-sized by shape, but it is
    // not a headline and must not split the page into blocks.
    let blocker = |index: usize| !is_rotated(&lines[index]) && headline(index) && (separator[index] || covers_two(index));
    let blockers: Vec<usize> = (0..count).filter(|index| blocker(*index)).collect();

    // A spanning line in the top band of the page (a headline or standfirst over the columns)
    // opens the page: it separates *every* column, because the text beside it belongs to the
    // article under it, not before it.
    let top = lines.iter().map(|line| line.rect[1]).fold(f32::INFINITY, f32::min);
    let bottom = lines.iter().map(|line| line.rect[3]).fold(f32::NEG_INFINITY, f32::max);
    let header = |index: usize| separator[index] && lines[index].rect[1] <= top + (bottom - top) * 0.15;
    // Within a band the flow is plain top-to-bottom in a column, left-to-right across columns.
    // Only article separators split bands: a spanning line in the top band of the page, and a
    // headline-sized line (a headline or pull quote, also one whose box reaches into two
    // columns, since headlines are often indented). Caption-sized spanning lines (figure
    // captions, credits) do not split: they sit beside the text and are emitted with their band.
    let band_of: Vec<usize> = (0..count)
        .map(|index| {
            let line = &lines[index];
            let mut bands = 0;
            for other in spanning.iter().chain(blockers.iter()) {
                let other = *other;
                if other == index {
                    continue;
                }
                let span = &lines[other];
                if header(other) {
                    // Never push another separator: a headline and the standfirst under it
                    // belong together, ahead of the columns.
                    if !separator[index] {
                        bands += 1;
                    }
                } else if blocker(other) {
                    // Below the headline (a line may start a hair above it, beside its first
                    // line) every column opens a new block — but only when the headline's
                    // columns carry body text above it, i.e. a second article is stacked under
                    // it. With only a kicker or a photo above, the headline tops its own
                    // columns and the flow stays plain left-to-right.
                    let splits = columns.iter().enumerate().any(|(column, _)| {
                        line_overlaps_column(span, &columns[column])
                            && lines.iter().enumerate().any(|(j, l)| {
                                // Body text above the headline, below the page's top band (the
                                // running head and folio there are furniture, not an article).
                                j != other && column_of[j] == Some(column) && l.rect[3] <= span.rect[1] && l.rect[1] > top + (bottom - top) * 0.15 && l.height() >= typical_height
                            })
                    });
                    if splits && line.rect[1] >= span.rect[1] - line.height() * 2.0 {
                        bands += 1;
                    }
                }
            }
            bands
        })
        .collect();
    let bands = band_of.iter().copied().max().map_or(0, |max| max + 1);

    let mut out = Vec::with_capacity(count);
    for band in 0..bands {
        let mut members: Vec<usize> = (0..count).filter(|index| band_of[*index] == band && !separator[*index]).collect();
        members.sort_by(|a, b| {
            column_of[*a].cmp(&column_of[*b]).then(lines[*a].rect[1].total_cmp(&lines[*b].rect[1])).then(lines[*a].rect[0].total_cmp(&lines[*b].rect[0]))
        });
        out.extend(members.into_iter().map(|index| lines[index].clone()));

        // The spanning lines that open the next band close this one, so they stay between the
        // text above and the text below.
        let mut separators: Vec<usize> = (0..count).filter(|index| band_of[*index] == band && separator[*index]).collect();
        separators.sort_by(|a, b| lines[*a].rect[1].total_cmp(&lines[*b].rect[1]).then(lines[*a].rect[0].total_cmp(&lines[*b].rect[0])));
        out.extend(separators.into_iter().map(|index| lines[index].clone()));
    }
    out
}

/// The page's lines in the order the paragraphs are built from (diagnostics).
pub fn page_lines(page: &PageText) -> Vec<Line> {
    order_lines(lines_of(page))
}

/// The columns detected on a page, left to right (diagnostics).
pub fn page_columns(page: &PageText) -> Vec<[f32; 2]> {
    detect_columns(&lines_of(page))
}

/// Paragraphs of one page, in reading order.
pub fn extract(page: &PageText) -> Vec<Paragraph> {
    let mut out: Vec<Paragraph> = Vec::new();
    let mut current: Vec<Line> = Vec::new();
    let raw = lines_of(page);
    let columns = detect_columns(&raw);
    let lines = order_lines(raw);
    let typical = typical_gap(&lines);
    for line in lines {
        // A rotated credit is not prose, and it must not break the sentence it sits beside.
        if is_rotated(&line) {
            continue;
        }
        if is_furniture(&line.text) {
            if let Some(paragraph) = to_paragraph(std::mem::take(&mut current)) {
                out.push(paragraph);
            }
            continue;
        }
        if !current.is_empty() && starts_new_paragraph(&current, &line, typical) {
            if let Some(paragraph) = to_paragraph(std::mem::take(&mut current)) {
                out.push(paragraph);
            }
        }
        current.push(line);
    }
    if let Some(paragraph) = to_paragraph(current) {
        out.push(paragraph);
    }
    merge_split_paragraphs(&mut out, &columns, typical);
    align_to_columns(&mut out, &columns);
    classify(&mut out);
    out
}

/// Re-join paragraphs that were split although they are one block: same column, same type
/// size, a gap within the normal leading tolerance, and the same left edge. The reading-order
/// bands can split a block that straddles a headline beside it (a teaser running past a
/// headline in the next column); a real paragraph break carries a first-line indent or extra
/// leading, so it is not merged.
fn merge_split_paragraphs(paragraphs: &mut Vec<Paragraph>, columns: &[[f32; 2]], typical: f32) {
    let mut out: Vec<Paragraph> = Vec::with_capacity(paragraphs.len());
    for paragraph in paragraphs.drain(..) {
        // The other half of a split block need not be adjacent in reading order (a headline in
        // a neighbouring column can sit between the two halves), so search back for the closest
        // paragraph that is the same block: same column, same type size, a vertical gap within
        // the normal leading tolerance, and no first-line indent — the fragment's first line
        // starts at the block's left edge, while a new paragraph's first line is indented
        // (its union box hides that, so compare the lines, not the rects).
        let first_left = paragraph.lines.first().map_or(paragraph.rect[0], |line| line.rect[0]);
        let candidate = out.iter().rev().position(|last| {
            let mut lefts: Vec<f32> = last.lines.iter().map(|line| line.rect[0]).collect();
            lefts.sort_by(f32::total_cmp);
            let block_left = lefts.get((lefts.len() - 1) / 2).copied().unwrap_or(last.rect[0]);
            column_of_rect(last.rect, columns) == column_of_rect(paragraph.rect, columns)
                && (paragraph.size - last.size).abs() <= last.size * 0.1
                && {
                    let gap = paragraph.rect[1] - last.rect[3];
                    gap >= -last.size && gap <= (typical * 2.0).max(last.size * 0.3)
                }
                && (first_left - block_left).abs() <= last.size
                // A fragment whose last line ends on a sentence stopper followed by a font
                // change is a paragraph of its own (the stopper rule in
                // `starts_new_paragraph`), so it is not merged back.
                && !(ends_sentence(&last.text) && match (last.lines.last(), paragraph.lines.first()) {
                    (Some(above), Some(below)) => above.font_end != below.font_start,
                    _ => false,
                })
        });
        if let Some(offset) = candidate {
            let index = out.len() - 1 - offset;
            let last = &mut out[index];
            let mut lines = std::mem::take(&mut last.lines);
            lines.extend(paragraph.lines);
            if let Some(merged) = to_paragraph(lines) {
                *last = merged;
            }
            continue;
        }
        out.push(paragraph);
    }
    *paragraphs = out;
}

/// A paragraph's box starts at the ink of its first glyph, which jitters by a fraction of a
/// point (`C` begins further left than `L`). Snapping the left edge to the column margin it
/// sits on keeps the markers beside consecutive paragraphs in line.
fn align_to_columns(paragraphs: &mut [Paragraph], columns: &[[f32; 2]]) {
    const SNAP: f32 = 2.5;
    for paragraph in paragraphs {
        let left = paragraph.rect[0];
        let nearest = columns.iter().map(|column| column[0]).min_by(|a, b| (left - *a).abs().total_cmp(&(left - *b).abs()));
        if let Some(margin) = nearest.filter(|margin| (left - margin).abs() <= SNAP) {
            paragraph.rect[0] = margin;
        }
    }
}

/// Label every paragraph of a page and drop the page furniture, so the article's text is what
/// remains. A running head or a folio sits in the margin in type smaller than the body; a
/// section label is short and all caps; a vertical photo credit is a degenerate strip.
fn classify(paragraphs: &mut Vec<Paragraph>) {
    if paragraphs.is_empty() {
        return;
    }
    let body = body_size(paragraphs);
    // The text block's extent, from the body-sized paragraphs only: a running head in small
    // type must not drag the top margin down past a section label that sits at the block's top.
    let mut top = f32::INFINITY;
    let mut bottom = f32::NEG_INFINITY;
    let mut block = false;
    for paragraph in paragraphs.iter().filter(|paragraph| paragraph.size >= body * 0.92 && paragraph.size <= body * 1.25) {
        block = true;
        top = top.min(paragraph.rect[1]);
        bottom = bottom.max(paragraph.rect[3]);
    }
    if !block {
        for paragraph in paragraphs.iter() {
            top = top.min(paragraph.rect[1]);
            bottom = bottom.max(paragraph.rect[3]);
        }
    }
    let margin = body * 2.0;
    let mut out = Vec::with_capacity(paragraphs.len());
    for mut paragraph in paragraphs.drain(..) {
        let width = paragraph.rect[2] - paragraph.rect[0];
        let height = paragraph.rect[3] - paragraph.rect[1];
        let characters = paragraph.text.chars().count();
        let letters_are_caps = paragraph.text.chars().filter(|c| c.is_alphabetic()).all(|c| c.is_uppercase());
        let at_margin = paragraph.rect[1] <= top + margin || paragraph.rect[3] >= bottom - margin;
        // A vertical strip: a photo credit set sideways. A big headline is wide, so it is kept
        // (and labelled Display below); only a tall, narrow strip is furniture.
        let degenerate = width < body * 0.9 && height > body * 4.0;
        // A short line of capitals is a section label or a kicker ("FDP-KRISE"), never body text.
        let label = characters <= 60 && letters_are_caps;
        // A one-line heading set a little larger than the body ("Journalismus, der Lösungen
        // vorstellt", "Teil 2: Annäherung") is display type: a sentence must not run through it.
        let kicker = paragraph.lines.len() <= 1 && characters <= 80 && paragraph.size - body > (body * 0.02).max(0.15);
        let furniture = degenerate
            || (at_margin && characters <= 60 && (paragraph.size < body * 0.9 || letters_are_caps));
        if furniture {
            continue;
        }
        paragraph.kind = if label || kicker || paragraph.size > body * 1.25 {
            Kind::Display
        } else if body - paragraph.size > (body * 0.05).max(0.45) {
            Kind::Caption
        } else {
            Kind::Body
        };
        out.push(paragraph);
    }
    *paragraphs = out;
}

/// The page's body type size: the size that carries most of the text. Sizes are bucketed to
/// half a point and weighted by characters, so a page's body dominates its headings, captions
/// and furniture.
pub fn body_size(paragraphs: &[Paragraph]) -> f32 {
    // Sizes are bucketed to half a point and weighted by characters, so the page's body wins.
    // The bucket's *mean* size is returned (not its rounded key), so a body set at 9.25 is not
    // reported as 9.5 and its 9.5 pt headings still stand out.
    let mut buckets: Vec<(i32, usize, f32)> = Vec::new();
    for paragraph in paragraphs {
        let key = (paragraph.size * 2.0).round() as i32;
        let weight = paragraph.text.chars().count().max(1);
        match buckets.iter_mut().find(|(bucket, _, _)| *bucket == key) {
            Some((_, total, sum)) => {
                *total += weight;
                *sum += paragraph.size * weight as f32;
            }
            None => buckets.push((key, weight, paragraph.size * weight as f32)),
        }
    }
    buckets.into_iter().max_by_key(|(_, weight, _)| *weight).map_or(10.0, |(_, weight, sum)| sum / weight as f32)
}

/// One flag per paragraph: whether it is article text (the only text a sentence is built from).
pub fn body_mask(paragraphs: &[Paragraph]) -> Vec<bool> {
    paragraphs.iter().map(Paragraph::is_body).collect()
}

/// The y positions (page view space, y down) of the display lines that separate articles:
/// paragraphs in display type much larger than the body (headlines, pull quotes), each of which
/// starts a new block in the reading order. For the debug overlay's separator rules.
pub fn article_separators(paragraphs: &[Paragraph]) -> Vec<f32> {
    let body = body_size(paragraphs);
    let mut tops: Vec<f32> = paragraphs.iter().filter(|p| p.kind == Kind::Display && p.size > body * 1.5).map(|p| p.rect[1]).collect();
    tops.sort_by(f32::total_cmp);
    tops
}

/// Punctuation that closes a sentence. A paragraph ending with one of these has finished the
/// last sentence it carries, so nothing runs on into the paragraph after it.
const TERMINATORS: [char; 7] = ['.', '!', '?', '…', '。', '！', '？'];

/// Quotes and brackets that belong to the sentence ending behind them.
const CLOSERS: [char; 12] = ['"', '\'', '”', '’', '»', '«', '›', ')', ']', '}', '」', '』'];

/// Opening quotes and brackets that belong to the sentence starting behind them. The guillemets
/// are listed in both sets: German sets them `»…«`, French `«…»`, and the extractor is not told
/// which language the document is in.
const OPENERS: [char; 12] = ['"', '\'', '“', '‘', '„', '»', '«', '‹', '(', '[', '「', '『'];

/// The last character of `text`, ignoring trailing quotes and brackets.
fn last_significant(text: &str) -> Option<char> {
    let mut chars = text.trim_end().chars().rev().peekable();
    while chars.peek().is_some_and(|c| CLOSERS.contains(c)) {
        chars.next();
    }
    chars.next()
}

/// The first character of `text`, ignoring a leading quote or bracket.
fn first_significant(text: &str) -> Option<char> {
    text.trim_start().trim_start_matches(|c| OPENERS.contains(&c)).chars().next()
}

/// The text without a trailing author's byline — two to four capitals set after the last full
/// stop ("… forderte. NIE"). The sentence ends at the stop before them.
fn without_byline(text: &str) -> &str {
    let trimmed = text.trim_end();
    let Some((head, tail)) = trimmed.rsplit_once(char::is_whitespace) else { return trimmed };
    let size = tail.chars().count();
    if (2..=4).contains(&size) && tail.chars().all(|c| c.is_ascii_uppercase()) {
        head.trim_end()
    } else {
        trimmed
    }
}

/// Whether a paragraph closes the last sentence it holds: it ends with a full stop, an
/// exclamation or a question mark, perhaps behind a closing quote or bracket (and perhaps
/// behind an author's byline).
pub fn ends_sentence(text: &str) -> bool {
    match last_significant(without_byline(text)) {
        Some(last) => TERMINATORS.contains(&last),
        None => true,
    }
}

/// Whether a paragraph leaves its last sentence open: it has text and does not end on terminal
/// punctuation. A heading and a mid-sentence fragment both look like this.
fn unfinished(paragraph: &Paragraph) -> bool {
    !paragraph.text.trim().is_empty() && !ends_sentence(&paragraph.text)
}

/// The signals that decide whether a sentence runs from one paragraph into the next, on a
/// column, page or article break. Every signal can be switched off, so a caller can relax the
/// join (or tighten it) without changing the geometry rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JoinOptions {
    /// Sentence stoppers: a paragraph ending on `.`, `!`, `?` … (behind a closing quote or a
    /// byline) has finished its sentence, so nothing runs on into the next paragraph.
    pub stoppers: bool,
    /// Font change: the two paragraphs are set at the same type size, or the run breaks — the
    /// next block is a deck or a new article in another size, not the tail of the sentence.
    pub font_change: bool,
    /// Extra space: the vertical gap between the two paragraphs is no wider than a normal
    /// leading step, or the run breaks — the paragraph below is a new paragraph set apart by
    /// extra leading, not the wrapped tail of the one above. Only meaningful within a page,
    /// where the two boxes share a column.
    pub space: bool,
}

impl Default for JoinOptions {
    fn default() -> Self {
        JoinOptions { stoppers: true, font_change: true, space: true }
    }
}

/// Whether two paragraphs are set at the same type size (within the page-break tolerance).
fn same_type_size(above: &Paragraph, below: &Paragraph) -> bool {
    (below.size - above.size).abs() <= above.size * 0.08
}

/// The vertical gap between two paragraphs of one page, in points (negative when the boxes
/// overlap, as after a column fold).
fn gap_between(above: &Paragraph, below: &Paragraph) -> f32 {
    below.rect[1] - above.rect[3]
}

/// Whether the gap between two paragraphs of one page carries extra leading: clearly wider
/// than the normal leading step of the paragraph above.
fn extra_space(above: &Paragraph, below: &Paragraph) -> bool {
    let normal = above.size * (above.line_spacing - 1.0).max(0.3);
    gap_between(above, below) > normal * 1.6
}

/// Why a step from one paragraph to the next does not join them into one sentence. For the
/// `--layout` diagnostics: tuning the heuristics needs to know which signal fired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinBreak {
    /// The paragraph above ends on a sentence stopper (or the one below is empty).
    Stopper,
    /// The two paragraphs are set at different type sizes.
    FontChange,
    /// Extra leading between the two paragraphs (within a page).
    ExtraSpace,
    /// The text alone does not carry the sentence on (a capital opening, nothing to continue).
    Text,
}

/// Whether the sentence of `above` runs on into `below`, two paragraphs adjacent in reading
/// order (the paragraph below, the top of the next column, or the top of the next page).
///
/// Ending on a comma, a dash or a colon plainly leaves the sentence open. Ending on a
/// lower-case (or caseless, as in CJK) word is only taken for a cut when `below` opens
/// mid-sentence too: a heading carries no full stop either, but the body under it starts a new
/// sentence with a capital.
///
/// `options` switches the extra signals: the sentence stoppers, a font change between the
/// paragraphs, and extra leading in the gap between them.
pub fn continues_into(above: &Paragraph, below: &Paragraph, options: JoinOptions) -> bool {
    continues_into_reason(above, below, options).is_ok()
}

/// [`continues_into`], with the reason the step does not join.
pub fn continues_into_reason(above: &Paragraph, below: &Paragraph, options: JoinOptions) -> Result<(), JoinBreak> {
    if options.stoppers && !unfinished(above) {
        return Err(JoinBreak::Stopper);
    }
    if options.font_change && !same_type_size(above, below) {
        return Err(JoinBreak::FontChange);
    }
    if options.space && extra_space(above, below) {
        return Err(JoinBreak::ExtraSpace);
    }
    let Some(last) = last_significant(&above.text) else {
        return Err(JoinBreak::Text);
    };
    if is_hyphen(last) || matches!(last, ',' | ';' | ':' | '–' | '—' | '(' | '[' | '«') {
        return Ok(());
    }
    if first_significant(&below.text).is_some_and(|first| !first.is_uppercase()) {
        Ok(())
    } else {
        Err(JoinBreak::Text)
    }
}

/// Whether the sentence of `above` runs on into `below` across a column or page break, where
/// `below` sits at the top of a column.
///
/// Such a break is a stronger hint than a paragraph break: a sentence cut at a column's bottom
/// carries on at the next column's top even when its next word begins with a capital — in German
/// every noun is capitalised, not just names, so case alone cannot decide at a column top. The
/// heading case is only a risk *within* a column, where the next paragraph after a title starts
/// a new sentence — at a column top the text is the tail of the column before.
///
/// A font change at the column top still breaks the run: a deck or the standfirst of a new
/// article that begins the column is set in another size, and it is not the tail of the
/// sentence the column before was cut on.
pub fn continues_at_boundary(above: &Paragraph, below: &Paragraph, options: JoinOptions) -> bool {
    continues_at_boundary_reason(above, below, options).is_ok()
}

/// [`continues_at_boundary`], with the reason the step does not join.
pub fn continues_at_boundary_reason(above: &Paragraph, below: &Paragraph, options: JoinOptions) -> Result<(), JoinBreak> {
    if options.stoppers && !unfinished(above) || below.text.trim().is_empty() {
        return Err(JoinBreak::Stopper);
    }
    if options.font_change && !same_type_size(above, below) {
        return Err(JoinBreak::FontChange);
    }
    let Some(last) = last_significant(&above.text) else {
        return Err(JoinBreak::Text);
    };
    if is_hyphen(last) || matches!(last, ',' | ';' | ':' | '–' | '—' | '(' | '[' | '«') || last.is_alphabetic() {
        Ok(())
    } else {
        Err(JoinBreak::Text)
    }
}

/// Whether the sentence of `above` runs on into `below` across a **page** break.
///
/// A lower-case opening is the continuation. A capital is one too when the next page carries on
/// at the same type size — German capitalises *all* its nouns (`… um ein paar` / `Ecken …`), so
/// the case alone cannot decide. A bigger size is a new article's standfirst or an advert
/// (`Als Einzelheft oder im Abo…`, `Sicherheit Wie der Wiener…`) and is rejected. A clause cut at
/// a comma, dash or colon is taken for a continuation whatever follows.
pub fn continues_across_page(above: &Paragraph, below: &Paragraph, options: JoinOptions) -> bool {
    continues_across_page_reason(above, below, options).is_ok()
}

/// [`continues_across_page`], with the reason the step does not join.
pub fn continues_across_page_reason(above: &Paragraph, below: &Paragraph, options: JoinOptions) -> Result<(), JoinBreak> {
    if (options.stoppers && !unfinished(above)) || below.text.trim().is_empty() {
        return Err(JoinBreak::Stopper);
    }
    let Some(last) = last_significant(&above.text) else {
        return Err(JoinBreak::Text);
    };
    let first = first_significant(&below.text);
    let same_size = !options.font_change || same_type_size(above, below);
    match last {
        _ if is_hyphen(last) => {
            if first.is_some_and(|first| first.is_lowercase()) || same_size {
                Ok(())
            } else {
                Err(JoinBreak::FontChange)
            }
        }
        ',' | ';' | ':' | '–' | '—' | '(' | '[' | '«' => Ok(()),
        // A word or sentence carried over the page break is set at the same size; a different
        // size is another article's text (or an advert) that merely starts lower-case by chance.
        _ => {
            if !same_size {
                Err(JoinBreak::FontChange)
            } else if last.is_alphabetic() && !last.is_uppercase() {
                Ok(())
            } else {
                Err(JoinBreak::Text)
            }
        }
    }
}


/// The sentence every paragraph belongs to, over only the paragraphs `keep` selects: a
/// caption, a figure or page furniture between two body paragraphs of one sentence does not
/// break the run. A paragraph `keep` leaves out is a run of its own.
///
/// `boundary[i]` marks a paragraph that sits at the top of a column: the step into it uses the
/// column-break rule, which lets a name that begins with a capital continue the sentence.
/// `separator[i]` marks an article separator (a spanning headline): a run never crosses one —
/// the text below it is another article, not the tail of the sentence above — while a caption or
/// a pull quote inside a column is still stepped over.
/// `options` carries the signals (sentence stoppers, font change, extra space) each step uses.
pub fn spans_filtered(paragraphs: &[Paragraph], keep: &[bool], boundary: &[bool], separator: &[bool], options: JoinOptions) -> Vec<(usize, usize)> {
    let selected: Vec<usize> = (0..paragraphs.len()).filter(|index| keep.get(*index).copied().unwrap_or(false)).collect();
    let runs = spans_of(paragraphs, &selected, boundary, separator, options);
    let mut spans: Vec<(usize, usize)> = (0..paragraphs.len()).map(|index| (index, index)).collect();
    for (slot, &index) in selected.iter().enumerate() {
        spans[index] = runs[slot];
    }
    spans
}

/// The runs over a selected sequence of paragraphs, as `(first, last)` paragraph indices.
fn spans_of(paragraphs: &[Paragraph], selected: &[usize], boundary: &[bool], separator: &[bool], options: JoinOptions) -> Vec<(usize, usize)> {
    let count = selected.len();
    let mut runs: Vec<(usize, usize)> = (0..count).map(|slot| (selected[slot], selected[slot])).collect();
    let runs_on: Vec<bool> = (0..count)
        .map(|slot| {
            slot + 1 < count && {
                let above = &paragraphs[selected[slot]];
                let below = &paragraphs[selected[slot + 1]];
                // An article separator between the two paragraphs (a spanning headline) ends
                // the sentence outright.
                if (selected[slot] + 1..selected[slot + 1]).any(|index| separator.get(index).copied().unwrap_or(false)) {
                    false
                } else {
                    // The extra-space signal only reads a gap between two *adjacent* paragraphs:
                    // when a caption or a figure is stepped over, the gap spans that figure and
                    // says nothing about the two body fragments.
                    let adjacent = selected[slot + 1] == selected[slot] + 1;
                    let step = if adjacent { options } else { JoinOptions { space: false, ..options } };
                    if boundary.get(selected[slot + 1]).copied().unwrap_or(false) {
                        continues_at_boundary(above, below, step)
                    } else {
                        continues_into(above, below, step)
                    }
                }
            }
        })
        .collect();
    // A paragraph starts a run unless the one before it runs on into it.
    let mut start = 0;
    for slot in 0..count {
        if slot > 0 && !runs_on[slot - 1] {
            start = slot;
        }
        runs[slot].0 = selected[start];
    }
    // Walking from the right, a paragraph that runs on shares the end of the one after it.
    let mut end = count.saturating_sub(1);
    for slot in (0..count).rev() {
        if runs_on[slot] {
            runs[slot].1 = selected[end];
        } else {
            end = slot;
            runs[slot].1 = selected[slot];
        }
    }
    runs
}

/// Join paragraphs translated as one, the way a paragraph's own lines are joined: a word broken
/// over the break is put back together, a hyphenated compound broken at the break keeps its
/// hyphen, otherwise a space separates them.
pub fn join_paragraph_text(paragraphs: &[&Paragraph]) -> String {
    let mut out = String::new();
    for paragraph in paragraphs {
        let piece = paragraph.text.trim();
        if out.is_empty() {
            out.push_str(piece);
        } else {
            join_piece(&mut out, piece);
        }
    }
    clean_soft_hyphens(&out)
}

/// The text of a run of paragraphs translated as one.
pub fn span_text(paragraphs: &[Paragraph], span: (usize, usize)) -> String {
    let refs: Vec<&Paragraph> = paragraphs[span.0..=span.1].iter().collect();
    join_paragraph_text(&refs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paragraph(text: &str) -> Paragraph {
        Paragraph { text: text.to_string(), rect: [0.0, 0.0, 100.0, 10.0], size: 10.0, line_spacing: 1.35, lines: Vec::new(), kind: Kind::Body }
    }

    fn paragraph_at(text: &str, rect: [f32; 4], size: f32) -> Paragraph {
        Paragraph { text: text.to_string(), rect, size, line_spacing: 1.35, lines: Vec::new(), kind: Kind::Body }
    }

    /// The page's runs with nothing filtered out, as the sentence tests want.
    fn spans(paragraphs: &[Paragraph]) -> Vec<(usize, usize)> {
        spans_filtered(paragraphs, &vec![true; paragraphs.len()], &vec![false; paragraphs.len()], &vec![false; paragraphs.len()], JoinOptions::default())
    }

    #[test]
    fn furniture_is_dropped_and_kinds_are_labelled() {
        let mut page = vec![
            paragraph_at("DER SPIEGEL 39 | 2026", [40.0, 5.0, 120.0, 12.0], 7.5),
            paragraph_at("Body text that starts here", [40.0, 40.0, 200.0, 130.0], 9.2),
            paragraph_at("A caption under a photo", [40.0, 300.0, 200.0, 320.0], 8.0),
            paragraph_at("and the sentence carries on", [40.0, 340.0, 200.0, 400.0], 9.2),
            paragraph_at("A Heading", [40.0, 500.0, 200.0, 520.0], 14.0),
        ];
        classify(&mut page);
        // The tiny running head in the top margin is gone; the rest is labelled.
        assert_eq!(page.len(), 4);
        assert_eq!(page[0].kind, Kind::Body);
        assert_eq!(page[1].kind, Kind::Caption);
        assert_eq!(page[2].kind, Kind::Body);
        assert_eq!(page[3].kind, Kind::Display);
        // A caption between two body fragments of one sentence does not break the run.
        let spans = spans_filtered(&page, &body_mask(&page), &vec![false; page.len()], &vec![false; page.len()], JoinOptions::default());
        assert_eq!(spans, vec![(0, 2), (1, 1), (0, 2), (3, 3)]);
    }

    #[test]
    fn a_closed_sentence_ends_the_run() {
        assert!(ends_sentence("The sentence stops here."));
        assert!(ends_sentence("Did it?"));
        assert!(ends_sentence("A quotation.\""));
        // German guillemets close on « (SPIEGEL sets »…«); French on ».
        assert!(ends_sentence("»Eine Frau muss eigenes Geld haben.«"));
        assert!(!ends_sentence("»Eine Frau muss eigenes Geld haben«"));
        assert!(ends_sentence("entmutigt mich das dermaßen.«"));
        assert!(ends_sentence("«La phrase est finie.»"));
        assert!(!ends_sentence("A heading without a stop"));
        assert!(!ends_sentence("A clause,"));
    }

    #[test]
    fn an_advertisement_is_not_a_page_continuation() {
        let options = JoinOptions::default();
        let article = |text: &str| paragraph_at(text, [0.0, 0.0, 100.0, 10.0], 9.2);
        let cut = article("in schweren Fällen wengis-");
        // A page that opens an advert or a new article is set larger: not the tail of the cut word.
        assert!(!continues_across_page(&cut, &paragraph_at("Als Einzelheft oder im Abo erhältlich", [0.0, 0.0, 100.0, 14.0], 12.9), options));
        assert!(!continues_across_page(&cut, &paragraph_at("Sicherheit zuerst.", [0.0, 0.0, 100.0, 11.0], 10.0), options));
        assert!(continues_across_page(&cut, &article("tens weiter."), options));
        // A capitalised German noun at the same size carries the sentence on across the page.
        assert!(continues_across_page(&article("mit der Benhamous Frau um ein paar"), &article("Ecken verbandelt sein soll."), options));
        // A clause cut at a comma still carries on whatever the next page opens with.
        assert!(continues_across_page(&article("wie folgt,"), &article("Ecken zuerst."), options));
        // A lower-case opening only continues the sentence at the same type size; a different
        // size is another article (or the line under an advert) that happens to start lower-case.
        assert!(continues_across_page(&article("Am Ende der Geschichte"), &article("geschuetzte Stadtsilhouette"), options));
        assert!(!continues_across_page(&article("Am Ende der Geschichte"), &paragraph_at("geschuetzte Stadtsilhouette", [0.0, 0.0, 100.0, 14.0], 12.9), options));
    }

    #[test]
    fn a_sentence_broken_over_a_column_is_one_run() {
        let page = vec![
            paragraph("The report ends here and"),
            paragraph("continues in the second column,"),
            paragraph("where the sentence finally stops."),
            paragraph("A new paragraph starts here."),
        ];
        let spans = spans(&page);
        assert_eq!(spans, vec![(0, 2), (0, 2), (0, 2), (3, 3)]);
        assert_eq!(span_text(&page, spans[0]), "The report ends here and continues in the second column, where the sentence finally stops.");
    }

    #[test]
    fn a_heading_is_not_glued_to_its_body() {
        let page = vec![paragraph("Introduction"), paragraph("The body begins with a capital.")];
        assert_eq!(spans(&page), vec![(0, 0), (1, 1)]);
    }

    #[test]
    fn an_article_separator_between_fragments_breaks_the_run() {
        let text = |text: &str, kind: Kind| Paragraph { text: text.to_string(), rect: [40.0, 0.0, 200.0, 10.0], size: 9.0, line_spacing: 1.35, lines: Vec::new(), kind };
        let page = vec![text("the sentence is cut", Kind::Body), text("Headline", Kind::Display), text("and carries on", Kind::Body)];
        let keep = vec![true, false, true];
        let boundary = vec![false; 3];
        // Without a separator the display line is stepped over and the run joins …
        let joined = spans_filtered(&page, &keep, &boundary, &vec![false; 3], JoinOptions::default());
        assert_eq!(joined, vec![(0, 2), (1, 1), (0, 2)]);
        // … but a separator between the fragments (a spanning headline) breaks it.
        let broken = spans_filtered(&page, &keep, &boundary, &vec![false, true, false], JoinOptions::default());
        assert_eq!(broken, vec![(0, 0), (1, 1), (2, 2)]);
    }

    #[test]
    fn a_kicker_a_hair_larger_than_the_body_is_display() {
        let body = "Ein laengerer Absatz Fliesstext, damit die Grundschrift die Seite bestimmt. ".repeat(8);
        let mut page = vec![
            paragraph_at(&body, [40.0, 100.0, 200.0, 300.0], 9.25),
            paragraph_at("Journalismus, der Loesungen vorstellt", [40.0, 320.0, 200.0, 330.0], 9.5),
            paragraph_at("Ein Bildtext unter einer Grafik", [40.0, 500.0, 200.0, 509.0], 8.6),
            paragraph_at("Noch ein Absatz Fliesstext.", [40.0, 520.0, 200.0, 530.0], 9.25),
        ];
        classify(&mut page);
        // The one-line advert/subhead is display type and the small photo caption a caption, so
        // neither takes part in the article's sentences.
        let kinds: Vec<Kind> = page.iter().map(|paragraph| paragraph.kind).collect();
        assert_eq!(kinds, vec![Kind::Body, Kind::Display, Kind::Caption, Kind::Body]);
    }

    #[test]
    fn a_column_break_takes_a_capital_next_word() {
        let options = JoinOptions::default();
        let above = paragraph("The sentence is cut here");
        let below = paragraph("Müller carries on.");
        // Within one column this is read as a title and a new sentence …
        assert!(!continues_into(&above, &below, options));
        // … but at a column top it is the tail of the sentence the column before was cut on.
        assert!(continues_at_boundary(&above, &below, options));
        assert!(!continues_at_boundary(&paragraph("A finished sentence."), &below, options));
    }


    #[test]
    fn the_sentence_stoppers_are_an_option() {
        let above = paragraph("A finished sentence.");
        let below = paragraph("and a lower-case tail");
        // With the stoppers on, a full stop closes the sentence …
        assert!(!continues_into(&above, &below, JoinOptions::default()));
        // … and with them off, the lower-case opening alone carries the run on.
        let relaxed = JoinOptions { stoppers: false, ..JoinOptions::default() };
        assert!(continues_into(&above, &below, relaxed));
    }

    #[test]
    fn a_font_change_breaks_the_run() {
        let options = JoinOptions::default();
        let above = paragraph_at("the sentence is cut", [40.0, 100.0, 200.0, 110.0], 9.2);
        // Within a page, a paragraph set in another size is a deck, not the tail.
        let resized = paragraph_at("and carries on", [40.0, 113.0, 200.0, 123.0], 11.0);
        assert!(!continues_into(&above, &resized, options));
        // At a column top, a new article's standfirst in a larger size is not the continuation.
        let deck = paragraph_at("Ecken verbandelt sein soll.", [0.0, 0.0, 100.0, 10.0], 12.9);
        assert!(!continues_at_boundary(&above, &deck, options));
        // With the font-change signal off, the column-top rule applies again.
        let relaxed = JoinOptions { font_change: false, ..JoinOptions::default() };
        assert!(continues_at_boundary(&above, &deck, relaxed));
    }

    #[test]
    fn extra_space_breaks_the_run_within_a_page() {
        let options = JoinOptions::default();
        let above = paragraph_at("the sentence is cut", [40.0, 100.0, 200.0, 110.0], 9.2);
        // Normal leading between the paragraphs: the sentence carries on.
        let tight = paragraph_at("and carries on", [40.0, 113.0, 200.0, 123.0], 9.2);
        assert!(continues_into(&above, &tight, options));
        // A wide gap (extra leading) before the next paragraph: a new paragraph, not a tail.
        let spaced = paragraph_at("and carries on", [40.0, 130.0, 200.0, 140.0], 9.2);
        assert!(!continues_into(&above, &spaced, options));
        // With the space signal off, the text alone decides again.
        let relaxed = JoinOptions { space: false, ..JoinOptions::default() };
        assert!(continues_into(&above, &spaced, relaxed));
    }

    #[test]
    fn a_word_broken_over_the_break_is_rejoined() {
        let page = vec![paragraph("The word contin-"), paragraph("ues without a stop.")];
        assert_eq!(span_text(&page, (0, 1)), "The word continues without a stop.");
    }

    #[test]
    fn a_compound_broken_over_a_page_break_keeps_its_hyphen() {
        // "…geplantes Mega-" at the bottom of one page, "Rechenzentrum im Ort." at the top of
        // the next: a capital after the hyphen is a compound, not a broken word, so the hyphen
        // stays and no space is added.
        let above = paragraph_at("Nun streitet die Gemeinde über ein geplantes Mega-", [0.0, 0.0, 100.0, 10.0], 9.2);
        let below = paragraph_at("Rechenzentrum im Ort. Das Projekt macht viele wütend.", [0.0, 0.0, 100.0, 10.0], 9.2);
        assert!(continues_across_page(&above, &below, JoinOptions::default()));
        let page = vec![
            paragraph("Nun streitet die Gemeinde über ein geplantes Mega-"),
            paragraph("Rechenzentrum im Ort. Das Projekt macht viele wütend."),
        ];
        assert_eq!(span_text(&page, (0, 1)), "Nun streitet die Gemeinde über ein geplantes Mega-Rechenzentrum im Ort. Das Projekt macht viele wütend.");
    }

    #[test]
    fn a_soft_hyphen_at_a_page_break_joins_the_compound() {
        // The layout emits a soft hyphen (U+00AD) wherever a word is broken at a line end:
        // "…geplantes Mega­" at the bottom of one page, "Rechenzentrum im Ort." at the top of
        // the next.
        let options = JoinOptions::default();
        let above = paragraph_at("Nun streitet die Gemeinde über ein geplantes Mega\u{00AD}", [0.0, 0.0, 100.0, 10.0], 9.2);
        let below = paragraph_at("Rechenzentrum im Ort. Das Projekt macht viele wütend.", [0.0, 0.0, 100.0, 10.0], 9.2);
        assert!(continues_across_page(&above, &below, options));
        assert!(continues_at_boundary(&above, &below, options));
        let page = vec![
            paragraph("Nun streitet die Gemeinde über ein geplantes Mega\u{00AD}"),
            paragraph("Rechenzentrum im Ort. Das Projekt macht viele wütend."),
        ];
        assert_eq!(span_text(&page, (0, 1)), "Nun streitet die Gemeinde über ein geplantes Mega-Rechenzentrum im Ort. Das Projekt macht viele wütend.");
    }

    #[test]
    fn a_soft_hyphen_at_a_line_break_is_removed() {
        // "Sie­ geszug" (soft hyphen at the line end) is the broken word "Siegeszug".
        let lines = vec![
            Line { text: "der weltweite Sie\u{00AD}".to_string(), rect: [0.0, 0.0, 100.0, 10.0], font_start: 0, font_end: 0 },
            Line { text: "geszug eines rechten".to_string(), rect: [0.0, 12.0, 100.0, 22.0], font_start: 0, font_end: 0 },
        ];
        assert_eq!(join_lines(&lines), "der weltweite Siegeszug eines rechten");
        // A soft hyphen inside the text: before a lower-case letter it vanishes, before a
        // capital it is a real compound hyphen ("Latino­Be­wegung" → "Latino-Bewegung").
        let lines = vec![
            Line { text: "das Epizentrum der Latino\u{00AD}Be\u{00AD}".to_string(), rect: [0.0, 0.0, 100.0, 10.0], font_start: 0, font_end: 0 },
            Line { text: "wegung in den USA".to_string(), rect: [0.0, 12.0, 100.0, 22.0], font_start: 0, font_end: 0 },
        ];
        assert_eq!(join_lines(&lines), "das Epizentrum der Latino-Bewegung in den USA");
    }

    #[test]
    fn a_byline_does_not_leave_the_sentence_open() {
        assert!(ends_sentence("Das forderte der Abgeordnete. NIE"));
        assert!(!ends_sentence("Das forderte der Abgeordnete"));
        // A trailing acronym is not a byline.
        assert!(!ends_sentence("Er lebt in den USA"));
    }

    #[test]
    fn a_section_kicker_is_display_not_body() {
        let mut page = vec![
            paragraph_at("DER SPIEGEL 39 | 2026", [40.0, 5.0, 120.0, 12.0], 7.5),
            paragraph_at("DEMOKRATIECHECK", [55.0, 40.0, 144.0, 50.0], 10.0),
            paragraph_at("Body text of the article", [40.0, 300.0, 200.0, 400.0], 9.2),
            paragraph_at("FDP-KRISE", [40.0, 500.0, 90.0, 510.0], 10.0),
            paragraph_at("Another body paragraph", [40.0, 520.0, 200.0, 600.0], 9.2),
        ];
        classify(&mut page);
        // The running head and the section label at the top of the text block are furniture; the
        // mid-page kicker stays, but as display type, never as body text a sentence is built from.
        let kinds: Vec<(Kind, &str)> = page.iter().map(|paragraph| (paragraph.kind, paragraph.text.as_str())).collect();
        assert_eq!(kinds, vec![(Kind::Body, "Body text of the article"), (Kind::Display, "FDP-KRISE"), (Kind::Body, "Another body paragraph")]);
    }

    #[test]
    fn a_headline_at_the_top_opens_the_page() {
        let line = |x0: f32, y0: f32, x1: f32, text: &str| Line { text: text.to_string(), rect: [x0, y0, x1, y0 + 10.0], font_start: 0, font_end: 0 };
        let mut lines = Vec::new();
        // Column 3 is full height, beside the headline.
        for i in 0..6 {
            lines.push(line(400.0, 60.0 + i as f32 * 12.0, 560.0, "c3"));
        }
        // A headline spans columns 1-2 at the top, with their text below it.
        lines.push(line(40.0, 60.0, 380.0, "headline"));
        for i in 0..3 {
            lines.push(line(40.0, 200.0 + i as f32 * 12.0, 190.0, "c1"));
        }
        for i in 0..3 {
            lines.push(line(220.0, 200.0 + i as f32 * 12.0, 370.0, "c2"));
        }
        let ordered = order_lines(lines);
        assert_eq!(ordered[0].text, "headline");
        assert_eq!(ordered[1].text, "c1");
        assert_eq!(ordered[4].text, "c2");
        assert_eq!(ordered[7].text, "c3");
    }

    #[test]
    fn stacked_articles_do_not_interleave() {
        // Two articles stacked on one page: the Bremen article over columns 2-3 under its
        // headline, the Militar article across all three columns under its headline (which is
        // indented, so its box sits mostly in column 2). The Militar body must be read as one
        // block after the Bremen body, not interleaved column by column.
        let line = |x0: f32, y0: f32, x1: f32, h: f32, text: &str| Line { text: text.to_string(), rect: [x0, y0, x1, y0 + h], font_start: 0, font_end: 0 };
        let mut lines = Vec::new();
        lines.push(line(27.0, 34.0, 90.0, 10.0, "folio"));
        // A teaser block above the second headline, below the page's top band.
        for i in 0..3 {
            lines.push(line(27.0, 200.0 + i as f32 * 12.0, 200.0, 10.0, "teaser"));
        }
        // Bremen: headline over columns 2-3, body in both columns.
        lines.push(line(254.5, 346.0, 522.2, 18.0, "bremen-headline"));
        for i in 0..3 {
            lines.push(line(211.4, 383.0 + i as f32 * 12.0, 385.1, 10.0, "b2"));
        }
        for i in 0..3 {
            lines.push(line(395.6, 383.0 + i as f32 * 12.0, 569.4, 10.0, "b3"));
        }
        // Militar: indented headline reaching into columns 1-2, body in all three columns.
        lines.push(line(130.5, 598.0, 277.7, 18.0, "militar-headline"));
        for i in 0..3 {
            lines.push(line(26.9, 635.0 + i as f32 * 12.0, 200.8, 10.0, "m1"));
            lines.push(line(211.4, 635.0 + i as f32 * 12.0, 385.1, 10.0, "m2"));
            lines.push(line(395.6, 582.0 + i as f32 * 12.0, 567.9, 10.0, "m3"));
        }
        let ordered = order_lines(lines);
        let texts: Vec<&str> = ordered.iter().map(|line| line.text.as_str()).collect();
        let pos = |text: &str| texts.iter().position(|t| *t == text).unwrap();
        assert!(pos("b2") < pos("b3"), "Bremen body reads column by column: {texts:?}");
        assert!(pos("b3") < pos("m1") && pos("m1") < pos("m2") && pos("m2") < pos("m3"), "the article below the headline is one block: {texts:?}");
    }

    #[test]
    fn an_inset_box_with_a_ragged_left_edge_stays_one_paragraph() {
        // A sidebar box inset from the column: every line starts a few points further right
        // than the column margin, with a ragged left edge, and is set slightly looser than the
        // body. It must not be split line by line — the box is one selection.
        let line = |x0: f32, y0: f32, x1: f32| Line { text: "text".to_string(), rect: [x0, y0, x1, y0 + 9.5], font_start: 0, font_end: 0 };
        let boxy = vec![
            line(60.3, 633.7, 263.5),
            line(52.2, 645.7, 270.4),
            line(44.7, 657.7, 277.7),
            line(49.5, 669.7, 274.4),
            line(55.1, 681.7, 266.8),
            line(47.1, 693.7, 274.8),
        ];
        let mut current: Vec<Line> = Vec::new();
        for line in boxy {
            if !current.is_empty() {
                assert!(!starts_new_paragraph(&current, &line, 1.3), "box line at x={} split the box", line.rect[0]);
            }
            current.push(line);
        }
        // A first-line indent of a real paragraph still breaks: body at 312, first line at 323.
        let body = line(312.0, 100.0, 438.0);
        let indented = line(323.1, 110.5, 438.0);
        assert!(starts_new_paragraph(&[body], &indented, 1.3));
    }

    #[test]
    fn a_block_split_by_a_neighbouring_headline_is_merged_again() {
        // A teaser running past a headline in the next column can be split across reading-order
        // bands: same column, same size, same left edge, normal gap — one paragraph again.
        let teaser = |y0: f32, y1: f32| Paragraph {
            text: "Plus text".to_string(),
            rect: [26.9, y0, 182.5, y1],
            size: 14.5,
            line_spacing: 1.24,
            lines: vec![Line { text: "Plus text".to_string(), rect: [26.9, y0, 182.5, y1], font_start: 0, font_end: 0 }],
            kind: Kind::Display,
        };
        let columns = [[26.9, 200.8]];
        let mut page = vec![teaser(167.0, 325.4), teaser(328.9, 361.4)];
        merge_split_paragraphs(&mut page, &columns, 1.3);
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].rect, [26.9, 167.0, 182.5, 361.4]);
        // A real first-line indent (left edge a line height further in) is not merged.
        let body = |x0: f32, y0: f32| Paragraph {
            text: "text".to_string(),
            rect: [x0, y0, 200.0, y0 + 9.2],
            size: 9.2,
            line_spacing: 1.14,
            lines: vec![Line { text: "text".to_string(), rect: [x0, y0, 200.0, y0 + 9.2], font_start: 0, font_end: 0 }],
            kind: Kind::Body,
        };
        let mut page = vec![body(35.6, 645.9), body(47.0, 656.9)];
        merge_split_paragraphs(&mut page, &columns, 1.3);
        assert_eq!(page.len(), 2);
        // A new paragraph whose first line is indented is not merged either — its union box
        // still starts at the block's left edge, so the first line's edge is what counts.
        let line = |x0: f32, y0: f32| Line { text: "text".to_string(), rect: [x0, y0, 200.0, y0 + 9.2], font_start: 0, font_end: 0 };
        let previous = Paragraph { text: "a".to_string(), rect: [27.1, 100.0, 200.0, 109.2], size: 9.2, line_spacing: 1.14, lines: vec![line(27.1, 100.0)], kind: Kind::Body };
        let indented = Paragraph { text: "b".to_string(), rect: [27.1, 110.5, 200.0, 129.9], size: 9.2, line_spacing: 1.14, lines: vec![line(38.2, 110.5), line(27.1, 120.7)], kind: Kind::Body };
        let mut page = vec![previous, indented];
        merge_split_paragraphs(&mut page, &columns, 1.3);
        assert_eq!(page.len(), 2);
    }

    #[test]
    fn article_separators_are_the_headline_sized_display_lines() {
        let body = "Ein langer Fliesstext, damit die Grundschrift die Seite bestimmt. ".repeat(8);
        let mut page = vec![
            paragraph_at(&body, [40.0, 100.0, 200.0, 300.0], 9.2),
            paragraph_at("Zwischenüberschrift", [40.0, 320.0, 200.0, 338.0], 18.0),
            paragraph_at("Noch ein Absatz.", [40.0, 400.0, 200.0, 430.0], 9.2),
        ];
        classify(&mut page);
        assert_eq!(article_separators(&page), vec![320.0]);
    }

    #[test]
    fn a_photo_caption_beside_a_full_column_does_not_reorder_columns() {
        // A photo over columns 1-2 with its caption, column 3 full height: the flow stays
        // left to right (col1, col2, col3) — the caption is not an article separator.
        let line = |x0: f32, y0: f32, x1: f32, h: f32, text: &str| Line { text: text.to_string(), rect: [x0, y0, x1, y0 + h], font_start: 0, font_end: 0 };
        let mut lines = Vec::new();
        // Caption spanning columns 1-2 at the top, beside column 3's full-height text.
        lines.push(line(35.6, 300.2, 353.2, 8.2, "caption"));
        for i in 0..3 {
            lines.push(line(35.6, 362.4 + i as f32 * 12.0, 207.6, 9.2, "c1"));
        }
        for i in 0..3 {
            lines.push(line(219.9, 362.4 + i as f32 * 12.0, 391.8, 9.2, "c2"));
        }
        for i in 0..5 {
            lines.push(line(404.1, 68.4 + i as f32 * 12.0, 576.0, 9.2, "c3"));
        }
        let ordered = order_lines(lines);
        let first = |t: &str| ordered.iter().position(|l| l.text.starts_with(t)).unwrap();
        assert!(first("c1") < first("c2") && first("c2") < first("c3"), "columns read left to right: {:?}", ordered.iter().map(|l| &l.text).collect::<Vec<_>>());
    }

    #[test]
    fn a_rotated_credit_does_not_swallow_a_body_line() {
        let credit = Line { text: "Foto: DER SPIEGEL".to_string(), rect: [40.0, 100.0, 44.5, 206.0], font_start: 0, font_end: 0 };
        let body = Line { text: "Ziel: sie dazu zu bringen".to_string(), rect: [52.0, 104.0, 200.0, 113.0], font_start: 0, font_end: 0 };
        assert!(is_rotated(&credit));
        assert!(!is_rotated(&body));
        // Even if the drop did not happen, the same-visual-line rule must not merge the strip
        // beside a body line into it.
        assert!(starts_new_paragraph(&[credit], &body, 2.0));
    }

    #[test]
    fn a_line_ending_on_a_sentence_stopper_closes_the_paragraph() {
        // The interview on page 110: the question and the answer are set as plain consecutive
        // lines (same size, same left edge, normal leading), but the question's last line ends
        // on "?" and the answer's on ".", so each is a paragraph of its own. The run-in label
        // ("Fian:", "SPIEGEL:") is set bold, so the font changes at the turn boundary.
        const REGULAR: u128 = 1;
        const BOLD: u128 = 2;
        let line = |y0: f32, text: &str| Line { text: text.to_string(), rect: [35.5, y0, 270.0, y0 + 14.5], font_start: REGULAR, font_end: REGULAR };
        let bold_start = |y0: f32, text: &str| Line { text: text.to_string(), rect: [35.5, y0, 270.0, y0 + 14.5], font_start: BOLD, font_end: REGULAR };
        let question = vec![
            bold_start(358.2, "SPIEGEL: Herr Fian, was hat Sie an unserem "),
            line(375.7, "Artikel gestört?"),
        ];
        let answer = bold_start(393.2, "Fian: Die herausragende Leistung Habecks, ");
        assert!(starts_new_paragraph(&question, &answer, 3.0));
        let answer_end = line(480.7, "lich machende Narrativ Söders.");
        let next_question = bold_start(498.2, "SPIEGEL: Mit der Einschätzung zielten wir ");
        assert!(starts_new_paragraph(&[answer.clone(), answer_end.clone()], &next_question, 3.0));
        // A line that does not end on a stopper keeps the paragraph together.
        let wrapped = line(410.7, "sein Energiekrisenmanagement, blieb ");
        assert!(!starts_new_paragraph(&[answer], &wrapped, 3.0));
        // A line-end full stop in the same font does not close the paragraph: a body paragraph
        // of several sentences stays one block.
        let sentence_end = line(320.0, "Der erste Satz endet hier.");
        let next_sentence = line(337.5, "Der zweite Satz folgt.");
        assert!(!starts_new_paragraph(&[sentence_end], &next_sentence, 3.0));
        // The re-merge of band-split blocks must not glue the two turns back together.
        let columns = [[35.5, 263.3]];
        let mut page = vec![
            Paragraph { text: "SPIEGEL: Herr Fian, was hat Sie an unserem Artikel gestört?".to_string(), rect: [35.5, 358.2, 284.4, 390.2], size: 9.2, line_spacing: 1.14, lines: question, kind: Kind::Body },
            Paragraph { text: "Fian: Die herausragende Leistung Habecks, sein Energiekrisenmanagement, blieb unerwähnt.".to_string(), rect: [35.5, 393.2, 278.3, 460.2], size: 9.2, line_spacing: 1.14, lines: vec![bold_start(393.2, "Fian: Die herausragende Leistung Habecks, "), line(410.7, "sein Energiekrisenmanagement, blieb "), line(428.2, "unerwähnt.")], kind: Kind::Body },
        ];
        merge_split_paragraphs(&mut page, &columns, 3.0);
        assert_eq!(page.len(), 2);
    }
}


