#set page(paper: "a4", margin: 2.2cm)
#set text(font: "New Computer Modern", size: 10.5pt)
#set heading(numbering: "1.1")
#show link: underline

#title[
  Sentences that break across columns, pages and articles
  #block(text(size: 0.55em, weight: "regular")[
    How `pdf-translate` finds the paragraph — actually the sentence — a clicked paragraph belongs to.
    Covers the pipeline in `src/paragraphs.rs` and `src/layout.rs`, including the changes merged in
    PR #2 (`c20078a`, "Join sentences with stoppers, font-change and extra-space signals").
  ])
]

#outline()

= Overview

A PDF page gives us glyphs. The unit the reader picks and the model translates is neither a glyph
nor a paragraph box but a *sentence run*: the run of `(page, paragraph index)` pairs in reading
order, from the paragraph that opens the sentence to the one that closes it, across column, page
and article boundaries. Its entry point is `layout::sentence_run` (`src/layout.rs:219`).

The pipeline that feeds it:

```
PageText (glyphs)
  │  lines_of / push_line_pieces        src/paragraphs.rs:87   split folded lines at column gutters
  ▼
Vec<Line> ──► detect_columns            src/paragraphs.rs:367  column extents from frequent left margins
  │
  ▼  order_lines                         src/paragraphs.rs:521  reading order: bands + column-by-column
Vec<Line> (ordered)
  │  extract: starts_new_paragraph (184), merge_split_paragraphs (670),
  │          align_to_columns (710), classify (724)
  ▼
Vec<Paragraph> with Kind (Body / Display / Caption), furniture dropped
  │  layout::analyze                     src/layout.rs:56       regions = runs of paragraphs in one column slot
  ▼
PageLayout { columns, regions }  ──►  sentence_run             src/layout.rs:219  the walk below
```

= Stage 1 — Lines from glyphs

`lines_of` (`src/paragraphs.rs:87`) groups glyphs by the text layer's `line_of` id. On multi-column
pages the layer can fold two columns into one baseline (left, right, left, right…), so
`push_line_pieces` (`src/paragraphs.rs:104`) splits a run wherever the forward gap exceeds
`max(0.8 × line height, 4.5 pt)` (a gutter) or a glyph jumps back left by more than `3 × height`
(the next column of a folded line).

= Stage 2 — Columns

`detect_columns` (`src/paragraphs.rs:367`) finds the page's column extents, left to right:

- Frequent left edges (clusters within 3 pt, at least `max(2, 5%)` of lines) become candidate margins.
- Each margin's extent is the *median* line start/end of its lines — not the widest — so a caption
  reaching across two columns does not stretch the column it starts in.
- Margins whose extents overlap by more than half the narrower one are union–find merged (an
  indented block belongs to its column).
- Groups with fewer than 3 lines (a marginal note, vertical text) are dropped.

`column_of_rect` (`src/paragraphs.rs:477`) assigns a box to a column: if the box overlaps more than
30% of *two* columns it is *spanning* and gets `None` (a headline or caption across the page);
otherwise the column with the nearest left edge.

= Stage 3 — Reading order

`order_lines` (`src/paragraphs.rs:521`) sorts lines top-to-bottom within a column, left-to-right
across columns (commit `135cfdb`). The page is split into *bands*, and only article separators split
bands (commit `4b106d8`):

- A *headline-sized* spanning line (height > 1.5 × the page's median line height, not rotated,
  and either spanning or reaching into two columns — headlines are often indented) starts a new
  block below it in *every* column, so two stacked articles never interleave. But only when the
  headline's columns actually carry body text *above* it (below the page's top 15% band, where the
  running head and folio are furniture): with only a kicker or a photo above, the headline tops its
  own columns and the flow stays plain left-to-right.
- A spanning line in the page's top band (a headline or standfirst over the columns) opens the page
  the same way.
- Caption-sized spanning lines (figure captions, credits) do *not* split bands — a column beside a
  figure caption keeps flowing.

= Stage 4 — Paragraphs

`extract` (`src/paragraphs.rs:631`) folds the ordered lines into paragraphs with
`starts_new_paragraph` (`src/paragraphs.rs:184`). A line continues the current paragraph only when
all of these hold: same visual line (side-by-side continuation, or wrap beside a drop cap), gap
within the leading tolerance (`max(2 × typical gap, 0.3 × height)`; a jump up more than a line
height is always a new block), type size within 28%, not the short-last-line + flush-left pattern,
no first-line indent (left edge more than one line height right of the paragraph's *median* left —
the median, so a sidebar box with a ragged left edge stays one paragraph, commit `2b98843`), no
pull-out to the left, and horizontal overlap with the block.

Then three fix-ups run:

- `merge_split_paragraphs` (`src/paragraphs.rs:670`, commits `86cc1f9`, `2f9045e`): the reading-order
  bands can split a block that straddles a headline in a neighbouring column. Fragments are re-joined
  when they share column, type size (±10%), a normal-leading gap, and — comparing the *first line's*
  left edge, not the union box — no first-line indent.
- `align_to_columns` (`src/paragraphs.rs:710`): snap the box's left edge to the column margin within
  2.5 pt (glyph ink jitters).
- `classify` (`src/paragraphs.rs:724`): drop page furniture (running head, folio, degenerate
  vertical strips, short all-caps margin labels) and label what remains: `Kind::Display` (all-caps
  label, one-line kicker slightly larger than body, or size > 1.25 × body), `Kind::Caption` (smaller
  than body), else `Kind::Body`. The body size is the character-weighted dominant size bucket
  (`body_size`, `src/paragraphs.rs:781`).

Only `Kind::Body` paragraphs carry sentences; `body_mask` (`src/paragraphs.rs:801`) is the per-page
flag vector.

= Stage 5 — Page layout: regions and column tops

`layout::analyze` (`src/layout.rs:56`) groups the page's paragraphs into *regions*: consecutive
paragraphs whose boxes sit in the same column slot (`column_of_rect`). A paragraph spanning two
columns is its own region with `column: None`. The first region seen in a column has
`opens_column = true` (commit `eb08372`). Each column's vertical extent is the union of its regions.

The *column tops* used by the sentence walk are computed by `boundaries` (`src/layout.rs:146`): the
first *body* paragraph of each region that sits in a column. Two PR #2 refinements:

- A kicker or headline at a region's start is not the continuation point — the first body paragraph
  below it is (commit `eb08372`).
- A column split by an article separator (a spanning headline) into two regions has a column top at
  *each* region: a sentence cut at the previous column's bottom carries on at the lower region's top
  too (commit `4b106d8`).

= Stage 6 — The sentence walk: `sentence_run`

`sentence_run` (`src/layout.rs:219`) takes all loaded pages (`LoadedPage = Option<(&[Paragraph],
&PageLayout)>`, `src/layout.rs:121`; an unloaded page ends the walk there) and returns the run as
`(page, paragraph)` pairs, capped at 256 paragraphs.

== Within a page

1. If the queried paragraph is not body text (a caption or display line), it is a run of its own.
2. Otherwise compute `spans_filtered` (`src/paragraphs.rs:1053`) over the `body_mask` with the
   `boundaries` mask and the `separators` mask: `spans_of` walks the *selected* (body) paragraphs and
   joins each adjacent pair when the step rule says the sentence runs on. A caption, pull quote or
   figure between two body fragments is stepped over — and the extra-space signal is disabled for a
   non-adjacent step (the gap then spans the figure and says nothing). But a *spanning headline*
   (a `separators` hit: display type > 1.5 × body whose region has no column) between the two
   fragments breaks the run outright — the text below it is another article, not the tail.
3. The step into a boundary-marked paragraph (a column top) uses `continues_at_boundary`; every
   other step uses `continues_into`.

== Across a page break

The run is extended backwards and forwards while it opens/closes the page's body text:

- `first_body` / `last_body` (`src/layout.rs:129,136`) — PR #2 change (commit `71a5846`): the first /
  last *body* paragraph that sits in a *column* region. A teaser box spanning the columns at the page
  edge is not where a sentence from the previous page carries on, so it no longer blocks the walk.
- The paragraphs at the break must also sit at their columns' geometric edges (`at_column_top` /
  `at_column_bottom`, `src/layout.rs`): a last body paragraph mid-column (a caption or figure below
  it) is not a page-bottom cut, and a first body paragraph mid-column is not a page-top continuation.
- The cross-page step uses the stricter `continues_across_page` (`src/paragraphs.rs:1005`), then the
  neighbouring page's own span is prepended/appended. The walk is capped at `MAX_RUN = 256`
  paragraphs (`src/layout.rs`).

== The three step predicates

All three take `JoinOptions` (`src/paragraphs.rs:874`, added in PR #2, commit `ac3df29`) — three
switchable signals that every step respects:

#table(
  columns: (1fr, 3fr),
  [*Signal*], [*Meaning*],
  [`stoppers`], [The paragraph above ends on `. ! ? … 。 ！ ？` (behind a closing quote/bracket, and behind a 2–4 capital byline): the sentence is finished, nothing runs on. `ends_sentence`, `src/paragraphs.rs:857`.],
  [`font_change`], [Both paragraphs are set at the same type size (±8%): a deck or a new article in another size is not the tail of the cut sentence. `same_type_size`, `src/paragraphs.rs:895`.],
  [`space`], [Within a page, the vertical gap is no wider than 1.6 × the normal leading step: extra leading means a new paragraph, not a wrapped tail. Only checked for adjacent paragraphs. `extra_space`, `src/paragraphs.rs:907`.],
)

#table(
  columns: (1.1fr, 3.9fr),
  [*Predicate*], [*Rule (after the signals pass)*],
  [`continues_into` #h(0pt)`src/paragraphs.rs:936` (within a column, adjacent paragraphs)],
  [The paragraph above ends on a hyphen, `, ; : – — ( [ «` → yes. Otherwise the paragraph below must open with a non-capital (`first_significant` skips opening quotes/brackets): a heading carries no full stop either, but the body under it starts with a capital. In German this rule has low recall — a continuation often starts with a capitalised noun too, since all nouns are capitalised — but within a column a paragraph break is usually semantic, so precision wins and the extra-space/font signals carry the decision.],
  [`continues_at_boundary` #h(0pt)`src/paragraphs.rs:976` (step onto a column top)],
  [Same open-enders (hyphen, comma, dash, colon, brackets) → yes; additionally *any alphabetic last character* → yes, because a sentence cut at a column's bottom carries on at the next column's top even when the next word begins with a capital — in German *all* nouns are capitalised, not just names, so case alone cannot decide there. The font-change signal still applies: a standfirst in another size at the column top breaks the run.],
  [`continues_across_page` #h(0pt)`src/paragraphs.rs:1005` (across a page break)],
  [Stricter, because a capital at the top of a new page is usually the next article's deck: a hyphen continues only into a lower-case word, or anywhere when the size matches (hyphenated compound, commit `709a49a`: "Mega-" / "Rechenzentrum"); a comma/dash/colon clause continues whatever follows; a plain word continues only when the last char is lower-case (or caseless, CJK) *and* the size matches — a capital continuation is accepted only at the same size, since German capitalises all nouns ("… um ein paar" / "Ecken …"), so size has to decide. A different size (an advert, a standfirst) is rejected.],
)

== Re-joining the text

`join_paragraph_text` / `span_text` (`src/paragraphs.rs:1115,1129`) join the run's fragments the way
lines are joined (`join_piece`, `src/paragraphs.rs:274`): a word broken over the break is put back
together (trailing hyphen + lower-case next → hyphen dropped, "wengis-" + "tens" → "wengistens"); a
hyphenated compound keeps its hyphen (trailing hyphen + capital → "Mega-" + "Rechenzentrum" →
"Mega-Rechenzentrum"); anything else gets a space. Hyphens recognised: `-`, U+2010, U+2011 and the
soft hyphen U+00AD that the layout inserts at line breaks (commit `8edfbc2`); `clean_soft_hyphens`
(`src/paragraphs.rs:297`) removes soft hyphens inside words, keeping a real compound hyphen before
a capital.

= Who consumes the run

- *Click a paragraph* (`src/app.rs:1424`): `sentence_run(doc, page, index)` → `run_text` (joined text)
  → the store key is `content_key` of the normalised text (`src/paragraphs.rs:72`, FNV-1a over
  whitespace-normalised text with soft hyphens dropped). The whole run is translated as one unit.
- *Right-click a paragraph* (`src/app.rs:1407`, commit `e1ab9bf`): copies `run_text` of the run to the
  clipboard — "Copied the sentence to the clipboard".
- *Translation card* (`src/app.rs:1374`): shows the translation of the whole run the hovered
  paragraph belongs to, in the paragraph's own format.
- *Debug overlay* (`draw_layout`, `src/app.rs:1871`): article separators as full-width rules
  (`article_separators`, `src/paragraphs.rs:808`), region labels, per-paragraph reading-order numbers
  coloured by region/column (commit `b36d46f`).
- *CLI*: `pdf-translate --layout file.pdf [page]` (`src/main.rs:105`) prints columns, regions and the
  runs that cross a column or page break.

= What PR #2 changed

#table(
  columns: (1.6cm, 3.4fr),
  [*Commit*], [*Change in the break-detection flow*],
  [`ac3df29`], [The `JoinOptions` signals (`stoppers`, `font_change`, `space`) threaded through `continues_into` / `continues_at_boundary` / `continues_across_page` and `spans_filtered`; `space` is disabled when a caption/figure is stepped over.],
  [`709a49a` / `8edfbc2`], [Hyphenated compounds broken across a page break stay one run; the soft hyphen U+00AD is treated as a hyphen at every break.],
  [`86cc1f9` / `2f9045e`], [Blocks split across reading-order bands are re-joined (`merge_split_paragraphs`), respecting the first-line indent.],
  [`135cfdb`], [Columns read left to right; only headlines split the page into bands.],
  [`eb08372`], [The first *body* paragraph of every region is marked as a column top (not a kicker above it).],
  [`4b106d8`], [A headline splits bands only when an article is stacked above it; a column split by a headline gets a column top at each region.],
  [`71a5846`], [Spanning teaser boxes at the page edge are ignored in the page-break walk (`first_body`/`last_body` require a column region).],
  [`e1ab9bf`], [Right-click copies the paragraph's whole sentence run.],
)

= Tests

The behaviour is pinned by unit tests next to the code: `src/layout.rs` (column tops vs. kickers,
headline-split columns, spanning teasers at the page edge, page-break joins, hyphenated compounds,
spanning headlines breaking runs, mid-column page edges not crossing) and `src/paragraphs.rs`
(stoppers/font/space options, the three predicates, separator mask, soft-hyphen joining,
reading-order bands, paragraph re-merging).

= Refinements applied after a review of the flow

- *Article separators hard-break runs*: a spanning headline-sized display paragraph between two
  body fragments now ends the sentence (`separators` in `src/layout.rs`, threaded into
  `spans_filtered` as a new mask). Previously only stoppers/font/space decided, so a stacked
  article in the same column could be glued on when the previous article lacked a terminal stop.
  In-column pull quotes are not spanning and are still stepped over.
- *Geometric page-edge check*: the page-break walk now requires the last body paragraph of a page
  to sit at its column's bottom and the first body paragraph of the next page at its column's top
  (within 3 line heights), so a mid-column paragraph is never read as a page-edge cut.
- *Diagnostics*: every predicate has a `*_reason` variant returning a `JoinBreak`
  (`src/paragraphs.rs`), and `layout::page_break_reason` reports why a page break does not join;
  `pdf-translate --layout` prints one line per page break.
- *Performance*: the paint loop memoizes `sentence_run` per paragraph per frame
  (`src/app.rs`), instead of recomputing a page's spans for every paragraph.
- *Minor*: `is_hyphen` also recognises U+2012; the run cap is the named `MAX_RUN` constant.
