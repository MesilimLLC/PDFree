//! Session OCR text for pages whose native text layer is missing or sparse.
//! Recognized words stay in memory for search, selection, and copy. This does
//! not rewrite the PDF until a later save path asks for a text layer.

use crate::detection::{ocr, snapshot};
use mupdf::{Buffer, pdf::PdfDocument};
use std::{path::Path, sync::atomic::AtomicBool};
use viewer_core::{PageText, SearchHit, TextGlyph, TextRect};

const SPARSE_GLYPHS: usize = 40;

pub(crate) fn needs_ocr(doc: &PdfDocument, page: usize, text: &PageText) -> bool {
    let glyphs = text
        .glyphs
        .iter()
        .filter(|glyph| !glyph.ch.is_whitespace())
        .count();
    glyphs == 0 || (glyphs < SPARSE_GLYPHS && page_has_image(doc, page))
}

fn page_has_image(doc: &PdfDocument, page: usize) -> bool {
    let Ok(page) = doc.find_page(page as i32) else {
        return false;
    };
    let Ok(Some(resources)) = page.get_dict_inheritable("Resources") else {
        return false;
    };
    resources_have_image(&resources, 0)
}

fn resources_have_image(resources: &mupdf::pdf::PdfObject, depth: usize) -> bool {
    if depth > 4 {
        return false;
    }
    let Ok(Some(xobjects)) = resources.get_dict("XObject") else {
        return false;
    };
    let Ok(len) = xobjects.dict_len() else {
        return false;
    };
    (0..len).any(|index| {
        let Some(object) = xobjects.get_dict_val(index as i32).ok().flatten() else {
            return false;
        };
        let subtype = object
            .get_dict("Subtype")
            .ok()
            .flatten()
            .and_then(|subtype| subtype.as_name().ok());
        match subtype.as_deref() {
            Some(b"Image") => true,
            Some(b"Form") => object
                .get_dict("Resources")
                .ok()
                .flatten()
                .is_some_and(|nested| resources_have_image(&nested, depth + 1)),
            _ => false,
        }
    })
}

pub(crate) fn recognize_page(
    doc: &PdfDocument,
    page: usize,
    language: &str,
    cancel: &AtomicBool,
) -> Result<PageText, String> {
    let input = snapshot(doc, page, format!("ocr-text-{page}"))?;
    let words = ocr(&input, 1, "6", language, cancel)?;
    Ok(page_text_from_words(&words))
}

pub(crate) fn merge_text(native: PageText, ocr: PageText) -> PageText {
    if native.glyphs.is_empty() {
        return ocr;
    }
    let native_glyphs = native.glyphs.clone();
    let mut merged = native;
    for glyph in ocr.glyphs {
        if overlaps_native_glyphs(&native_glyphs, glyph.bounds) {
            continue;
        }
        merged.glyphs.push(glyph);
    }
    order_glyphs(&mut merged);
    merged
}

pub(crate) fn ocr_additions(native: &PageText, ocr: PageText) -> PageText {
    PageText {
        glyphs: ocr
            .glyphs
            .into_iter()
            .filter(|glyph| !overlaps_native(native, glyph.bounds))
            .collect(),
        truncated: ocr.truncated,
    }
}

fn order_glyphs(text: &mut PageText) {
    text.glyphs.sort_by(|left, right| {
        left.bounds
            .top
            .total_cmp(&right.bounds.top)
            .then(left.bounds.left.total_cmp(&right.bounds.left))
    });
    let mut line = 0usize;
    let mut previous: Option<TextRect> = None;
    for glyph in &mut text.glyphs {
        if let Some(prev) = previous {
            let same_line =
                (glyph.bounds.top - prev.top).abs() < (prev.bottom - prev.top).max(1.0) * 0.6;
            if !same_line {
                line += 1;
            }
        }
        glyph.line = line;
        previous = Some(glyph.bounds);
    }
}

pub(crate) fn search_page(page: usize, text: &PageText, query: &str) -> Vec<SearchHit> {
    let needle = fold_chars(query.trim());
    if needle.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut line_start = 0;
    while line_start < text.glyphs.len() {
        let line = text.glyphs[line_start].line;
        let mut line_end = line_start + 1;
        while line_end < text.glyphs.len() && text.glyphs[line_end].line == line {
            line_end += 1;
        }
        let mut hay = Vec::new();
        let mut owners = Vec::new();
        for (index, glyph) in text.glyphs[line_start..line_end].iter().enumerate() {
            for folded in fold_chars(&glyph.ch.to_string()) {
                hay.push(folded);
                owners.push(index);
            }
        }
        let mut from = 0;
        while from + needle.len() <= hay.len() {
            if hay[from..from + needle.len()] == needle {
                let mut rects = Vec::new();
                let mut last = None;
                for owner in &owners[from..from + needle.len()] {
                    if last != Some(*owner) {
                        rects.push(text.glyphs[line_start + owner].bounds);
                        last = Some(*owner);
                    }
                }
                if !rects.is_empty() {
                    hits.push(SearchHit { page, rects });
                }
                from += needle.len();
            } else {
                from += 1;
            }
        }
        line_start = line_end;
    }
    hits
}

fn fold_chars(text: &str) -> Vec<char> {
    text.chars().flat_map(char::to_lowercase).collect()
}

fn page_text_from_words(words: &[crate::detection::Word]) -> PageText {
    let mut output = PageText::default();
    let mut line = 0usize;
    let mut previous: Option<TextRect> = None;
    for word in words {
        if word.text.trim().is_empty() {
            continue;
        }
        if let Some(prev) = previous {
            let same_line =
                (word.rect.top - prev.top).abs() < (prev.bottom - prev.top).max(1.0) * 0.6;
            if !same_line {
                line += 1;
            } else {
                output.glyphs.push(TextGlyph {
                    ch: ' ',
                    line,
                    bounds: TextRect {
                        left: prev.right,
                        top: prev.top.min(word.rect.top),
                        right: word.rect.left.max(prev.right),
                        bottom: prev.bottom.max(word.rect.bottom),
                    },
                });
            }
        }
        let chars: Vec<char> = word.text.chars().collect();
        let width = (word.rect.right - word.rect.left).max(0.1);
        let step = width / chars.len().max(1) as f32;
        for (index, ch) in chars.iter().enumerate() {
            output.glyphs.push(TextGlyph {
                ch: *ch,
                line,
                bounds: TextRect {
                    left: word.rect.left + step * index as f32,
                    top: word.rect.top,
                    right: word.rect.left + step * (index + 1) as f32,
                    bottom: word.rect.bottom,
                },
            });
        }
        previous = Some(word.rect);
        if output.glyphs.len() >= crate::constants::MAX_GLYPHS {
            output.truncated = true;
            break;
        }
    }
    output
}

/// Write a new PDF whose sparse pages carry an invisible OCR text layer.
pub fn write_searchable_copy(input: &Path, output: &Path, language: &str) -> Result<usize, String> {
    write_searchable_copy_with_cancel(input, output, language, None, &AtomicBool::new(false))
}

pub fn write_searchable_copy_with_cancel(
    input: &Path,
    output: &Path,
    language: &str,
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<usize, String> {
    if output.exists() {
        return Err("The output file already exists.".into());
    }
    let mut doc = PdfDocument::open(input.to_str().ok_or("The PDF path is not valid text.")?)
        .map_err(|error| error.to_string())?;
    if doc.needs_password().map_err(|error| error.to_string())? {
        let Some(password) = password else {
            return Err("This PDF needs a password.".into());
        };
        if !doc
            .authenticate(password)
            .map_err(|error| error.to_string())?
        {
            return Err("The password was rejected.".into());
        }
    }
    if !crate::forms::permissions(&doc).contains(mupdf::pdf::Permission::COPY) {
        return Err("Copying is not permitted.".into());
    }
    let pages = doc.page_count().map_err(|error| error.to_string())? as usize;
    let mut written = 0usize;
    for page in 0..pages {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err("Searchable copy cancelled.".into());
        }
        let native = native_page_text(&doc, page)?;
        if !needs_ocr(&doc, page, &native) {
            continue;
        }
        let ocr = recognize_page(&doc, page, language, cancel)?;
        let additions = ocr_additions(&native, ocr);
        if additions.glyphs.is_empty() {
            continue;
        }
        append_invisible_text(&mut doc, page, &additions)?;
        written += 1;
    }
    let staging = output.with_file_name(format!(
        ".{}.searchable-{}.pdf",
        output
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("pdfree"),
        std::process::id()
    ));
    let save = doc
        .save(
            staging
                .to_str()
                .ok_or("The output path is not valid text.")?,
        )
        .map_err(|error| error.to_string());
    if let Err(error) = save {
        let _ = std::fs::remove_file(&staging);
        return Err(error);
    }
    if let Err(error) = crate::files::move_no_replace(&staging, output) {
        let _ = std::fs::remove_file(&staging);
        return Err(error.to_string());
    }
    Ok(written)
}

fn native_page_text(doc: &PdfDocument, page: usize) -> Result<PageText, String> {
    let loaded = doc
        .load_page(page as i32)
        .map_err(|error| error.to_string())?;
    let bounds = loaded.bounds().map_err(|error| error.to_string())?;
    let text = loaded
        .to_text_page(mupdf::TextPageFlags::empty())
        .map_err(|error| error.to_string())?;
    let mut output = PageText::default();
    let mut line = 0;
    for block in text.blocks() {
        for row in block.lines() {
            for ch in row.chars() {
                if let Some(value) = ch.char() {
                    let quad = ch.quad();
                    let points = [quad.ul, quad.ur, quad.ll, quad.lr];
                    output.glyphs.push(TextGlyph {
                        ch: value,
                        line,
                        bounds: TextRect {
                            left: points
                                .iter()
                                .map(|p| p.x - bounds.x0)
                                .fold(f32::INFINITY, f32::min),
                            top: points
                                .iter()
                                .map(|p| p.y - bounds.y0)
                                .fold(f32::INFINITY, f32::min),
                            right: points
                                .iter()
                                .map(|p| p.x - bounds.x0)
                                .fold(f32::NEG_INFINITY, f32::max),
                            bottom: points
                                .iter()
                                .map(|p| p.y - bounds.y0)
                                .fold(f32::NEG_INFINITY, f32::max),
                        },
                    });
                }
            }
            line += 1;
        }
    }
    Ok(output)
}

fn append_invisible_text(
    doc: &mut PdfDocument,
    page: usize,
    text: &PageText,
) -> Result<(), String> {
    let loaded = doc
        .load_page(page as i32)
        .map_err(|error| error.to_string())?;
    let bounds = loaded.bounds().map_err(|error| error.to_string())?;
    let font = doc
        .new_object_from_str(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        )
        .map_err(|error| error.to_string())?;
    let font = doc.add_object(&font).map_err(|error| error.to_string())?;
    let mut page_obj = doc
        .find_page(page as i32)
        .map_err(|error| error.to_string())?;
    let mut resources = page_resources(doc, &page_obj)?;
    let mut fonts = resources
        .get_dict("Font")
        .ok()
        .flatten()
        .unwrap_or_else(|| doc.new_dict().unwrap());
    fonts
        .dict_put("PDFreeOCR", font)
        .map_err(|error| error.to_string())?;
    resources
        .dict_put("Font", fonts)
        .map_err(|error| error.to_string())?;
    page_obj
        .dict_put("Resources", resources)
        .map_err(|error| error.to_string())?;

    let mut content = String::from("q BT 3 Tr\n");
    let mut index = 0;
    while index < text.glyphs.len() {
        let glyph = &text.glyphs[index];
        if glyph.ch.is_control() || glyph.ch.is_whitespace() {
            index += 1;
            continue;
        }
        let start = index;
        let mut end = index + 1;
        while end < text.glyphs.len()
            && text.glyphs[end].line == glyph.line
            && !text.glyphs[end].ch.is_whitespace()
            && !text.glyphs[end].ch.is_control()
        {
            end += 1;
        }
        let first = &text.glyphs[start];
        let size = (first.bounds.bottom - first.bounds.top).clamp(4.0, 72.0);
        let x = bounds.x0 + first.bounds.left;
        let y = bounds.y1 - first.bounds.bottom;
        content.push_str(&format!(
            "/PDFreeOCR {size:.2} Tf 1 0 0 1 {x:.2} {y:.2} Tm\n("
        ));
        for item in &text.glyphs[start..end] {
            for ch in item.ch.to_string().chars() {
                match ch {
                    '(' | ')' | '\\' => {
                        content.push('\\');
                        content.push(ch);
                    }
                    c if c.is_ascii() => content.push(c),
                    c => {
                        if let Some(byte) = winansi(c) {
                            content.push_str(&format!("\\{byte:03o}"));
                        } else {
                            content.push('?');
                        }
                    }
                }
            }
        }
        content.push_str(") Tj\n");
        index = end;
    }
    content.push_str("ET Q\n");
    let stream = doc
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).map_err(|error| error.to_string())?,
            None,
            false,
        )
        .map_err(|error| error.to_string())?;
    // Keep the original page content and append the invisible text layer.
    let existing = page_obj
        .get_dict("Contents")
        .map_err(|error| error.to_string())?;
    if let Some(existing) = existing {
        if existing.is_array().map_err(|error| error.to_string())? {
            let mut array = existing.copy_array().map_err(|error| error.to_string())?;
            array
                .array_push(stream)
                .map_err(|error| error.to_string())?;
            page_obj
                .dict_put("Contents", array)
                .map_err(|error| error.to_string())?;
        } else {
            let mut array = doc.new_array().map_err(|error| error.to_string())?;
            array
                .array_push(existing)
                .map_err(|error| error.to_string())?;
            array
                .array_push(stream)
                .map_err(|error| error.to_string())?;
            page_obj
                .dict_put("Contents", array)
                .map_err(|error| error.to_string())?;
        }
    } else {
        page_obj
            .dict_put("Contents", stream)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn page_resources(
    doc: &PdfDocument,
    page_obj: &mupdf::pdf::PdfObject,
) -> Result<mupdf::pdf::PdfObject, String> {
    if let Some(direct) = page_obj
        .get_dict("Resources")
        .map_err(|error| error.to_string())?
    {
        return Ok(direct);
    }
    let mut resources = doc.new_dict().map_err(|error| error.to_string())?;
    if let Some(inherited) = page_obj
        .get_dict_inheritable("Resources")
        .map_err(|error| error.to_string())?
    {
        let len = inherited.dict_len().map_err(|error| error.to_string())?;
        for index in 0..len {
            let Some(key) = inherited
                .get_dict_key(index as i32)
                .map_err(|error| error.to_string())?
            else {
                continue;
            };
            let Some(value) = inherited
                .get_dict_val(index as i32)
                .map_err(|error| error.to_string())?
            else {
                continue;
            };
            let name = key.as_name().map_err(|error| error.to_string())?;
            resources
                .dict_put(std::str::from_utf8(&name).unwrap_or(""), value)
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(resources)
}

fn overlaps_native(native: &PageText, bounds: TextRect) -> bool {
    overlaps_native_glyphs(&native.glyphs, bounds)
}

fn overlaps_native_glyphs(glyphs: &[TextGlyph], bounds: TextRect) -> bool {
    glyphs.iter().any(|glyph| {
        let overlap_w = glyph.bounds.right.min(bounds.right) - glyph.bounds.left.max(bounds.left);
        let overlap_h = glyph.bounds.bottom.min(bounds.bottom) - glyph.bounds.top.max(bounds.top);
        overlap_w > 0.0 && overlap_h > 0.0
    })
}

fn winansi(ch: char) -> Option<u8> {
    match ch {
        ' '..='~' => Some(ch as u8),
        '\u{00A0}'..='\u{00FF}' => Some(ch as u8),
        '€' => Some(0x80),
        '‚' => Some(0x82),
        'ƒ' => Some(0x83),
        '„' => Some(0x84),
        '…' => Some(0x85),
        '†' => Some(0x86),
        '‡' => Some(0x87),
        'ˆ' => Some(0x88),
        '‰' => Some(0x89),
        'Š' => Some(0x8A),
        '‹' => Some(0x8B),
        'Œ' => Some(0x8C),
        'Ž' => Some(0x8E),
        '‘' => Some(0x91),
        '’' => Some(0x92),
        '“' => Some(0x93),
        '”' => Some(0x94),
        '•' => Some(0x95),
        '–' => Some(0x96),
        '—' => Some(0x97),
        '˜' => Some(0x98),
        '™' => Some(0x99),
        'š' => Some(0x9A),
        '›' => Some(0x9B),
        'œ' => Some(0x9C),
        'ž' => Some(0x9E),
        'Ÿ' => Some(0x9F),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(ch: char, line: usize, left: f32) -> TextGlyph {
        TextGlyph {
            ch,
            line,
            bounds: TextRect {
                left,
                top: 0.0,
                right: left + 1.0,
                bottom: 1.0,
            },
        }
    }

    #[test]
    fn search_maps_multibyte_matches_to_the_right_glyphs() {
        let text = PageText {
            glyphs: "café latte"
                .chars()
                .enumerate()
                .map(|(index, ch)| glyph(ch, 0, index as f32))
                .collect(),
            truncated: false,
        };
        let hits = search_page(0, &text, "LATTE");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rects.len(), 5);
        assert!((hits[0].rects[0].left - 5.0).abs() < f32::EPSILON);
        let accented = search_page(0, &text, "café");
        assert_eq!(accented.len(), 1);
        assert_eq!(accented[0].rects.len(), 4);
        assert!((accented[0].rects[0].left - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn merge_keeps_a_native_footer_after_the_ocr_body() {
        let native = PageText {
            glyphs: vec![TextGlyph {
                ch: '1',
                line: 0,
                bounds: TextRect {
                    left: 0.0,
                    top: 20.0,
                    right: 1.0,
                    bottom: 21.0,
                },
            }],
            truncated: false,
        };
        let ocr = PageText {
            glyphs: "Body"
                .chars()
                .enumerate()
                .map(|(index, ch)| glyph(ch, 0, index as f32))
                .collect(),
            truncated: false,
        };
        let merged = merge_text(native, ocr);
        let text: String = merged.glyphs.iter().map(|glyph| glyph.ch).collect();
        assert_eq!(text, "Body1");
        assert_eq!(merged.glyphs.last().unwrap().ch, '1');
        assert!(merged.glyphs[0].line < merged.glyphs.last().unwrap().line);
    }
}
