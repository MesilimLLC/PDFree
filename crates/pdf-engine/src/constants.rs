//! Centralized magic numbers and limits used across the pdf-engine crate.
//! All limits are documented with their rationale.

/// Maximum number of pages a document may have before being rejected.
pub const MAX_PAGES: usize = 1_000_000;

/// Maximum active pages kept in one form request. An 8K portrait window at the
/// minimum zoom can show more than 40 16:9 pages at once, so this is above the
/// old limit and leaves room for short pages.
pub const MAX_ACTIVE_FORM_PAGES: usize = 64;

/// Maximum number of pages requested in a single forms query. Three spare
/// slots keep a pending target, the review page, and a waiting navigation
/// target beside the active layout.
pub const MAX_FORM_PAGES: usize = MAX_ACTIVE_FORM_PAGES + 3;

/// Maximum number of form problems one completion check reports. The list is
/// meant for a person to work through, so a longer tail adds no value and
/// makes the scan wait on unreadable documents.
pub const MAX_FORM_ISSUES: usize = 100;

/// Maximum number of pages requested in a single links query.
pub const MAX_LINK_PAGES: usize = 16;

/// Maximum number of pages requested in a single text query.
pub const MAX_TEXT_PAGES: usize = 16;

/// Maximum number of pages requested in a single notes query.
pub const MAX_NOTES_PAGES: usize = 16;

/// Maximum number of pages requested in a single thumbnails query.
pub const MAX_THUMBNAIL_PAGES: usize = 32;

/// Capacity of the render queue used for tile dispatch.
pub const RENDER_QUEUE_CAPACITY: usize = 128;

/// Maximum tile width or height in pixels.
pub const MAX_TILE_DIMENSION: u32 = 512;

/// Channel send timeout in milliseconds.
pub const CHANNEL_SEND_TIMEOUT_MILLIS: u64 = 10;

/// Channel receive timeout in milliseconds.
pub const CHANNEL_RECV_TIMEOUT_MILLIS: u64 = 10;

/// Wake channel receive timeout in milliseconds.
pub const WAKE_RECV_TIMEOUT_MILLIS: u64 = 2;

/// Priority assigned to thumbnail render requests.
pub const THUMBNAIL_PRIORITY: u32 = u32::MAX;

/// Maximum width for thumbnail pages in PDF points.
pub const THUMBNAIL_WIDTH_MAX: f32 = 140.0;

/// Maximum height for thumbnail pages in PDF points.
pub const THUMBNAIL_HEIGHT_MAX: f32 = 160.0;

/// Minimum scale factor applied to thumbnails.
pub const THUMBNAIL_SCALE_MIN: f32 = 1.0;

/// Scale numerator used when computing thumbnail scale from width.
pub const THUMBNAIL_WIDTH_SCALE: f32 = 140.0;

/// Scale numerator used when computing thumbnail scale from height.
pub const THUMBNAIL_HEIGHT_SCALE: f32 = 160.0;

/// Factor used to convert scale_milli to a floating-point scale.
pub const SCALE_MILLI_FACTOR: f32 = 1000.0;

/// Value used to clear a new pixmap (white).
pub const CLEAR_COLOR: u8 = 255;

/// Alpha value for fully opaque pixels.
pub const ALPHA_OPAQUE: u8 = 255;

/// Maximum number of annotations processed per page before truncation.
pub const MAX_ANNOTATIONS_PER_PAGE: usize = 10_000;

/// Maximum number of annotations returned per page.
pub const MAX_ANNOTATIONS_RETURNED: usize = 256;

/// Maximum total bytes of annotation data per page.
pub const MAX_ANNOTATION_BYTES: usize = 256 * 1024;

/// Maximum text length for note annotations.
pub const MAX_TEXT_LENGTH: usize = 16_384;

/// Maximum quad count for highlight annotations.
pub const MAX_QUAD_COUNT: usize = 1000;

/// Maximum pages supported for editing operations.
pub const MAX_EDIT_PAGES: usize = 100_000;

/// Maximum number of PDF files that can be inserted in one operation.
pub const MAX_INSERT_PATHS: usize = 16;

/// Maximum nesting depth for imported PDF object graphs.
pub const MAX_IMPORT_DEPTH: usize = 64;

/// Maximum number of nodes in an imported object graph.
pub const MAX_IMPORT_NODES: usize = 100_000;

/// Maximum size of a single imported stream in bytes.
pub const MAX_STREAM_BYTES: usize = 64 * 1024 * 1024;

/// Maximum total size of all imported streams in bytes.
pub const MAX_TOTAL_STREAM_BYTES: usize = 128 * 1024 * 1024;

/// Maximum array length in imported objects.
pub const MAX_IMPORT_ARRAY_LEN: usize = 10_000;

/// Maximum appearance states inspected in a PDF widget dictionary.
pub const MAX_APPEARANCE_STATES: usize = 10_000;

/// Maximum dictionary length in imported objects.
pub const MAX_IMPORT_DICT_LEN: usize = 2000;

/// Maximum number of outline entries before truncation.
pub const MAX_OUTLINE_ENTRIES: usize = 4096;

/// Maximum characters in an outline title.
pub const MAX_OUTLINE_TITLE_CHARS: usize = 512;

/// Maximum outline tree depth.
pub const MAX_OUTLINE_DEPTH: usize = 32;

/// Maximum number of links per page before truncation.
pub const MAX_LINKS: usize = 1024;

/// Maximum URI characters before treating as unsupported.
pub const MAX_URI_CHARS: usize = 8192;

/// Maximum characters in a truncated URI.
pub const MAX_TRUNCATED_URI_CHARS: usize = 256;

/// Maximum search query characters.
pub const MAX_SEARCH_QUERY_CHARS: usize = 512;

/// Maximum glyphs extracted per page.
pub const MAX_GLYPHS: usize = 100_000;

/// Maximum search hits before truncation.
pub const MAX_HITS: usize = 10_000;

/// Maximum number of pages in one detection chunk. A larger run reads the
/// pages in chunks and installs all results as one edit.
pub const DETECTION_CHUNK_PAGES: usize = 100;

/// Number of pages recognized at the same time. Each page runs one OCR
/// process, so this also bounds CPU and memory use during a scan.
pub const DETECTION_PARALLEL_PAGES: usize = 3;

/// Number of unchanged source documents whose page results stay cached.
pub const DETECTION_CACHE_FILES: usize = 4;

/// Maximum cached pages for one source document. This matches the edit page
/// limit, so a large document can reuse every page. The memory cache also has
/// a byte limit for each source.
pub const DETECTION_CACHE_PAGES: usize = 100_000;

/// Maximum total bytes of detection page cache on disk. Older source results
/// are removed first, so one large document cannot fill the profile.
pub const DETECTION_DISK_CACHE_BYTES: u64 = 32 * 1024 * 1024;

/// Maximum bytes for one cached source document. A larger result is not
/// stored; recognition still succeeds. The same estimate bounds the memory
/// cache for one source, so four sources stay near 32 MiB. Page pixels and
/// raw OCR output are never cached; field labels derived from OCR may be
/// retained.
pub const DETECTION_CACHE_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Maximum number of detected fields before aborting.
pub const MAX_DETECTION_FIELDS: usize = 2_000;

/// Maximum number of detected fields in candidate output.
pub const MAX_CANDIDATE_FIELDS: usize = 512;

/// OCR timeout in seconds per page.
pub const OCR_TIMEOUT_SECS: u64 = 30;

/// OCR poll interval in milliseconds.
pub const OCR_POLL_MILLIS: u64 = 20;

/// OCR output size limit in bytes.
pub const OCR_OUTPUT_LIMIT: usize = 4 * 1024 * 1024 + 1;

/// Maximum TSV lines parsed from OCR output.
pub const MAX_TSV_LINES: usize = 20_001;

/// Maximum OCR words per page.
pub const MAX_OCR_WORDS: usize = 10_000;

/// Dark pixel threshold for deskew (0-255).
pub const DARK_PIXEL_THRESHOLD: u8 = 210;

/// Minimum points required for deskew analysis.
pub const MIN_POINTS_FOR_DESKEW: usize = 50;

/// Deskew angle range in degrees (symmetric).
pub const DESKEW_ANGLE_MAX_DEGREES: i32 = 20;

/// Deskew angle step in degrees.
pub const DESKEW_ANGLE_STEP_DEGREES: f32 = 0.25;

/// Minimum angle (radians) to consider deskewing.
pub const DESKEW_MIN_ANGLE_RADIANS: f32 = 0.35_f32.to_radians();

/// Base threshold for binarization.
pub const THRESHOLD_BASE: u8 = 170;

/// Offset added to Otsu threshold.
pub const THRESHOLD_OFFSET: i32 = 24;

/// Minimum threshold after clamping.
pub const THRESHOLD_MIN: u8 = 180;

/// Maximum threshold after clamping.
pub const THRESHOLD_MAX: u8 = 235;

/// Downsample factor for raster shape analysis.
pub const RASTER_DOWNSCALE_FACTOR: u32 = 2;

/// Padding in PDF points around a native glyph box when blanking text ink
/// before raster shape analysis. Covers the anti-aliased fringe a glyph
/// paints outside its tight box without reaching into a neighboring control.
pub const TEXT_INK_MASK_PAD: f32 = 0.75;

/// Maximum lookback when pairing raster runs.
pub const MAX_RUNS_LOOKBACK: usize = 64;

/// Maximum runs before stopping raster analysis.
pub const MAX_RUNS: usize = 10_000;

/// Maximum lookahead when pairing runs.
pub const MAX_PAIR_LOOKAHEAD: usize = 256;

/// Minimum shape height in PDF points.
pub const MIN_SHAPE_HEIGHT: f32 = 4.0;

/// Maximum candidate field height in PDF points. Tall notes and table cells
/// need more room than a single text line.
pub const MAX_FIELD_HEIGHT: f32 = 480.0;

/// Minimum height for a closed box or table cell to be multi-line.
pub const MULTILINE_MIN_HEIGHT: f32 = 28.0;

/// Top inset where a large area can hold a small caption. Text below this
/// belongs to the page body, so the area is not an empty answer box.
pub const MULTILINE_CONTENT_INSET: f32 = 18.0;

/// A row label must sit near a tall cell's vertical center to name it.
pub const TABLE_ROW_LABEL_CENTER_TOLERANCE: f32 = 12.0;

/// Maximum shape height in PDF points.
pub const MAX_SHAPE_HEIGHT: f32 = MAX_FIELD_HEIGHT;

/// Width range for shape detection (PDF points).
pub const SHAPE_WIDTH_RANGE: (f32, f32) = (35.0, 450.0);

/// Maximum corner coordinate difference for pairing.
pub const MAX_CORNER_DIFF: usize = 3;

/// Maximum dark fraction inside a small raster box's edges. An empty control
/// is mostly white inside and a checked one carries only a thin mark; a
/// solid interior is ornament ink, merged letters, or a bullet, not a box.
pub const MAX_BOX_INTERIOR_DARK: f32 = 0.65;

/// Minimum fill ratio for round shape acceptance.
pub const MIN_FILL_RATIO: usize = 65;

/// Crop top padding in PDF points.
pub const CROP_TOP_PAD: f32 = 50.0;

/// Crop right padding in PDF points.
pub const CROP_RIGHT_PAD: f32 = 180.0;

/// Crop bottom padding in PDF points.
pub const CROP_BOTTOM_PAD: f32 = 30.0;

/// Crop left offset in PDF points.
pub const CROP_LEFT_OFFSET: f32 = 300.0;

/// OCR downsample factor for the primary pass.
pub const OCR_FACTOR_PRIMARY: u32 = 2;

/// OCR downsample factor for the secondary pass.
pub const OCR_FACTOR_SECONDARY: u32 = 1;

/// OCR page segmentation mode for the primary pass.
pub const OCR_PSM_PRIMARY: &str = "3";

/// OCR page segmentation mode for the secondary pass.
pub const OCR_PSM_SECONDARY: &str = "11";

/// Base confidence score for detected fields with a label.
pub const SCORE_WITH_LABEL: f32 = 0.76;

/// Base confidence score for detected fields without a label.
pub const SCORE_WITHOUT_LABEL: f32 = 0.58;

/// OCR confidence weight added to the base score.
pub const SCORE_OCR_WEIGHT: f32 = 0.22;

/// Maximum score for unclosed shapes without native confirmation.
pub const SCORE_MAX_UNCLOSED: f32 = 0.86;

/// Score threshold below which a field is marked for review.
pub const REVIEW_THRESHOLD: f32 = viewer_core::REVIEW_SCORE_THRESHOLD;

/// A section heading must sit at least this far above a field, so the field's
/// own caption is not mistaken for its heading.
pub const HEADING_MIN_GAP: f32 = 10.;

/// An uppercase or section-marker heading may sit closer above a field than
/// prose can: reusing it as the field's name is never wrong, unlike the
/// field's own weak caption.
pub const HEADING_STRONG_MIN_GAP: f32 = 3.;

/// How far above a field to look for a section heading.
pub const HEADING_MAX_GAP: f32 = 260.;

/// A short line can be a heading without a section marker.
pub const HEADING_MAX_WORDS: usize = 6;

/// Do not join words across a wide gap; that is a second column, not a heading.
pub const HEADING_JOIN_GAP: f32 = 24.;

/// Long section text is not a usable label.
pub const HEADING_MAX_CHARS: usize = 90;

/// A section marker is a small preference over a nearby title line.
pub const HEADING_RANK_BONUS: f32 = 20.;

/// Overlap threshold for blocked-field exclusion.
pub const BLOCKED_OVERLAP_THRESHOLD: f32 = 0.2;

/// Reverse overlap threshold for blocked-field exclusion.
pub const BLOCKED_OVERLAP_REVERSE_THRESHOLD: f32 = 0.5;

/// Overlap threshold between found fields.
pub const FOUND_OVERLAP_THRESHOLD: f32 = 0.6;

/// Overlap threshold between word and shape rects.
pub const WORD_OVERLAP_THRESHOLD: f32 = 0.6;

/// Minimum width for open (non-closed) shapes.
pub const MIN_OPEN_SHAPE_WIDTH: f32 = 60.0;

/// OCR tokens at most this long that touch a scanned checkbox are part of the
/// box, not a field label.
pub const MAX_CHECKBOX_OCR_CHARS: usize = 2;

/// Short tokens at full confidence are native words, not noisy scan marks.
pub const CHECKBOX_OCR_NOISE_CONFIDENCE: f32 = 0.99;

/// A short OCR token must also be no wider than this multiple of the box.
/// A wider token is a word in a heading that happens to overlap the box.
pub const CHECKBOX_OCR_WIDTH_FACTOR: f32 = 1.5;

/// How far above the first table row to look for a lead-in line such as
/// "as follows".
pub const TABLE_LEAD_IN_MAX_GAP: f32 = 60.0;

/// How far above the "as follows" line the lead-in sentence may start.
pub const TABLE_LEAD_IN_LINE_REACH: f32 = 32.0;

/// Minimum gap between a table cell and the column header above it.
pub const TABLE_HEADER_MIN_GAP: f32 = 2.0;

/// Maximum gap between a table cell and the column header above it.
pub const TABLE_HEADER_MAX_GAP: f32 = 400.0;

/// Maximum distance from a capital-contribution heading to its first row.
pub const TABLE_CAPITAL_HEADING_MAX_GAP: f32 = 240.0;

/// Maximum vertical distance between rows of one table column.
pub const TABLE_ROW_MAX_SPAN: f32 = 400.0;

/// Maximum words in a table column header.
pub const TABLE_HEADER_MAX_WORDS: usize = 4;

/// Minimum gutter between a table row label and its first cell.
pub const TABLE_ROW_HEADER_MIN_GAP: f32 = 18.0;

/// Maximum gap left of a table cell for its row label.
pub const TABLE_ROW_HEADER_MAX_GAP: f32 = 360.0;

/// Maximum words in a table row label.
pub const TABLE_ROW_HEADER_MAX_WORDS: usize = 6;

/// Grid detection left/right tolerance in PDF points.
pub const GRID_TOLERANCE: f32 = 3.0;

/// Grid detection height tolerance in PDF points.
pub const GRID_HEIGHT_TOLERANCE: f32 = 3.0;

/// Grid detection top range (min, max) in PDF points.
pub const GRID_TOP_RANGE: (f32, f32) = (3.0, 100.0);

/// Grid height factor for grouping.
pub const GRID_HEIGHT_FACTOR: f32 = 1.5;

/// Minimum rows for grid detection.
pub const GRID_MIN_ROWS: usize = 2;

/// Checkbox vertical tolerance in PDF points.
pub const CHECKBOX_VERTICAL_TOLERANCE: f32 = 14.0;

/// Checkbox right-side maximum in PDF points.
pub const CHECKBOX_RIGHT_MAX: f32 = 180.0;

/// Checkbox left-side maximum in PDF points.
pub const CHECKBOX_LEFT_MAX: f32 = 300.0;

/// Checkbox above maximum in PDF points.
pub const CHECKBOX_ABOVE_MAX: f32 = 22.0;

/// Checkbox above maximum (alternate) in PDF points.
pub const CHECKBOX_ABOVE_MAX_ALT: f32 = 28.0;

/// Checkbox left minimum in PDF points.
pub const CHECKBOX_LEFT_MIN: f32 = 10.0;

/// Minimum checkbox size in PDF points for a scanned raster square. Smaller
/// squares are usually letters or punctuation, not form controls. A label
/// must support a box below the nominal size.
pub const MIN_RASTER_CHECKBOX_SIZE: f32 = 6.0;

/// Largest checkbox or radio box in PDF points. Larger shapes need a clear
/// option label; they can be scan marks or table cells.
pub const MAX_CHECKBOX_SIZE: f32 = 36.0;

/// Smallest scanned checkbox size without extra label evidence.
pub const CHECKBOX_STANDARD_MIN_RASTER: f32 = 8.0;

/// Largest checkbox size without extra label evidence.
pub const CHECKBOX_STANDARD_MAX: f32 = 22.0;

/// Maximum difference between a checkbox width and height in PDF points.
pub const CHECKBOX_SQUARE_TOLERANCE: f32 = 6.0;

/// Minimum label confidence for a box outside the nominal size. A weak OCR
/// token beside a small glyph is not enough evidence for a form control.
pub const EXTENDED_CHECKBOX_LABEL_CONFIDENCE: f32 = 0.5;

/// A weak, prose-like caption is accepted for a small scan box when the
/// caption sits beside it. A larger box needs a clear caption.
pub const CHECKBOX_WEAK_LABEL_MAX_SIZE: f32 = 16.0;

/// Minimum fill for a compact raster component to be a filled control mark.
pub const MIN_FILLED_CHECKBOX_FILL: usize = 45;

/// Minimum fill for a compact component with a dark center to be a marked
/// control. Handwritten ticks and filled centres can leave a light border.
pub const MIN_MARKED_CHECKBOX_FILL: usize = 15;

/// Maximum distance from a radio circle to its right-side option label.
pub const RADIO_OPTION_LABEL_GAP: f32 = 48.0;

/// Maximum vertical difference between a round control and its option label.
pub const RADIO_OPTION_LABEL_TOP: f32 = 12.0;

/// Maximum words in a radio option label.
pub const RADIO_OPTION_MAX_WORDS: usize = 6;

/// Maximum characters in a radio option label.
pub const RADIO_OPTION_MAX_CHARS: usize = 60;

/// Minimum vertical or horizontal distance between two radio options.
pub const RADIO_OPTION_MIN_GAP: f32 = 8.0;

/// Maximum vertical or horizontal distance between two radio options.
pub const RADIO_OPTION_MAX_GAP: f32 = 120.0;

/// Maximum left or top difference for two aligned radio options.
pub const RADIO_OPTION_ALIGNMENT: f32 = 5.0;

/// Certification date part row tolerance in PDF points.
pub const DATE_PART_ROW_TOLERANCE: f32 = 1.0;

/// Maximum gap after the day blank to the word "day" in PDF points.
pub const DATE_PART_DAY_GAP: f32 = 12.0;

/// Maximum gap before the month blank to the word "of" in PDF points.
pub const DATE_PART_OF_GAP: f32 = 12.0;

/// Maximum gap before the year blank to "19" or "20" in PDF points.
pub const DATE_PART_YEAR_GAP: f32 = 8.0;

/// Vertical tolerance for certification date words in PDF points.
pub const DATE_PART_LINE_TOLERANCE: f32 = 16.0;

/// Same-line vertical tolerance in PDF points.
pub const SAME_LINE_TOLERANCE: f32 = 5.0;

/// Direct label vertical tolerance in PDF points.
pub const DIRECT_LABEL_VERTICAL_TOLERANCE: f32 = 12.0;

/// Maximum gap below a blank for a caption that names it.
pub const BELOW_LABEL_GAP: f32 = 24.0;

/// A label for an open line must reach down to the line. A word that ends
/// higher than this sits above the blank, often in a table header.
pub const OPEN_LINE_LABEL_OVERLAP: f32 = 6.0;

/// A caption below a blank starts at its left edge, not at the edge of a
/// neighbouring field on the line below. Allow a small offset.
pub const BELOW_CAPTION_START_TOLERANCE: f32 = 8.0;

/// Maximum gap between a printed blank and a short caption on its right.
/// "________ Address" names the blank; a farther word belongs elsewhere.
pub const RIGHT_CAPTION_MAX_GAP: f32 = 12.0;

/// Maximum words taken from a right-side caption.
pub const RIGHT_CAPTION_MAX_WORDS: usize = 3;

/// Maximum vertical step between the tops of two stacked blank lines that
/// belong to one answer block, such as a three-line address.
pub const STACKED_LINE_MAX_STEP: f32 = 18.0;

/// Maximum width of a caption below a printed blank that names it. A full
/// prose line under a blank is body text, not a caption.
pub const BELOW_CAPTION_MAX_WIDTH: f32 = 160.0;

/// Bottom margin that can contain page footer text.
pub const FOOTER_MARGIN: f32 = 80.0;

/// Direct label left maximum in PDF points.
pub const DIRECT_LABEL_LEFT_MAX: f32 = 300.0;

/// Maximum gap between a currency mark and the printed blank it starts.
pub const CURRENCY_MARK_MAX_GAP: f32 = 8.0;

/// Radio group top maximum in PDF points.
pub const RADIO_GROUP_TOP_MAX: f32 = 180.0;

/// Radio group left maximum in PDF points.
pub const RADIO_GROUP_LEFT_MAX: f32 = 30.0;

/// Radio group top difference threshold in PDF points.
pub const RADIO_GROUP_TOP_DIFF: f32 = 5.0;

/// Maximum options per form field.
pub const MAX_FIELD_OPTIONS: usize = 256;

/// Maximum suppressed fields list length.
pub const MAX_SUPPRESSED_FIELDS: usize = 2_000;

/// Maximum widgets per page preview.
pub const MAX_WIDGETS_PER_PAGE: usize = 512;

/// Maximum selection values parsed.
pub const MAX_SELECTION_VALUES: usize = 256;

/// Maximum decimals for form fields.
pub const MAX_DECIMALS: u8 = 12;

/// Default decimals for form fields.
pub const DEFAULT_DECIMALS: u8 = 2;

/// Default date format for form fields.
pub const DEFAULT_DATE_FORMAT: &str = "YYYY-MM-DD";
/// Neutral number pattern for fields created without a local choice.
pub const DEFAULT_NUMBER_FORMAT: &str = "1,234.56";

/// Maximum radio kids per group.
pub const MAX_RADIO_KIDS: usize = 2_000;

/// Maximum button group kids.
pub const MAX_BUTTON_KIDS: usize = 10_000;

/// Maximum fields created per operation.
pub const MAX_CREATE_FIELDS: usize = 2_000;

/// Maximum fields in a values file and in one import edit. A larger form is
/// reported as truncated instead of building an unbounded response.
pub const MAX_SHEET_FIELDS: usize = 2_000;

/// OCR source DPI for rendering pages.
pub const OCR_SOURCE_DPI: f32 = 300.0;

/// PDF standard DPI.
pub const PDF_STANDARD_DPI: f32 = 72.0;

/// Maximum total pixels for detection rendering.
pub const DETECTION_MAX_PIXELS: f64 = 18_000_000.0;

/// Maximum dimension for detection rendering.
pub const DETECTION_MAX_DIMENSION: f32 = 8192.0;

/// Minimum scale for detection rendering.
pub const DETECTION_MIN_SCALE: f32 = 0.5;

/// Maximum words per page during detection.
pub const MAX_WORDS: usize = 10_000;

/// Maximum value length for detected words.
pub const MAX_VALUE_LEN: usize = 4096;

/// Maximum drawings per page during detection.
pub const MAX_DRAWINGS: usize = 10_000;

/// Minimum curve count for circle detection.
pub const MIN_CURVE_COUNT: usize = 4;

/// Circle width range in PDF points.
pub const CIRCLE_WIDTH_RANGE: (f32, f32) = (5.0, 22.0);

/// Maximum width-height difference for circles.
pub const MAX_CIRCLE_DIFF: f32 = 3.0;

/// Maximum items per drawing.
pub const MAX_ITEMS_PER_DRAWING: usize = 1024;

/// Minimum line length in PDF points.
pub const MIN_LINE_LENGTH: f32 = 35.0;

/// Maximum scratch directory attempts.
pub const MAX_SCRATCH_ATTEMPTS: usize = 100;
