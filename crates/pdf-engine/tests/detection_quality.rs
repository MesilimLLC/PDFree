//! A separate qualification set: layouts and raster degradations are not the
//! small development fixtures in detection.rs. Ground truth is authored here.
use mupdf::{Buffer, Colorspace, Image, Matrix, pdf::PdfDocument};
use pdf_engine::{Engine, Event};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use viewer_core::{FieldKind, TextRect};
fn transform(r: TextRect, angle: f32, cx: f32, cy: f32) -> TextRect {
    let (s, c) = angle.sin_cos();
    let mut b = TextRect {
        left: f32::INFINITY,
        top: f32::INFINITY,
        right: f32::NEG_INFINITY,
        bottom: f32::NEG_INFINITY,
    };
    for (x, y) in [
        (r.left, r.top),
        (r.right, r.top),
        (r.right, r.bottom),
        (r.left, r.bottom),
    ] {
        let (x, y) = (x - cx, y - cy);
        let (x, y) = (c * x - s * y + cx, s * x + c * y + cy);
        b.left = b.left.min(x);
        b.right = b.right.max(x);
        b.top = b.top.min(y);
        b.bottom = b.bottom.max(y);
    }
    b
}
fn fixture_parameters(index: usize) -> (usize, u32) {
    let category = index % 6;
    let shift = if (120..144).contains(&index) {
        20 + (index as u32 / 6 % 4) * 5
    } else {
        (index as u32 / 6 % 4) * 5
    };
    (category, shift)
}
const FORM_WIDTH: f32 = 440.;
const FORM_HEIGHT: f32 = 620.;
const CROP_MARGIN: f32 = 50.;
const SHIFTED_OPTION_LEFT: f32 = 240.;
const SHIFTED_OPTION_TOP: f32 = 195.;
const SHIFTED_OPTION_SIZE: f32 = 14.;
const SHIFTED_OPTION_GAP: f32 = 40.;
const SHIFTED_SCAN_OFFSET: (f32, f32) = (4., 3.);
/// Geometry for one scanned side-by-side square Yes/No form.
#[derive(Clone, Copy)]
struct HorizontalScanCase {
    left: f32,
    top: f32,
    size: f32,
    // Distance between the left edges of the two options.
    stride: f32,
    heading_left: f32,
    heading_top: f32,
    scan_offset: (f32, f32),
    stem: &'static str,
    context: &'static str,
}
const HORIZONTAL_SCAN_CASES: [HorizontalScanCase; 2] = [
    HorizontalScanCase {
        left: 60.,
        top: 120.,
        size: 12.,
        stride: 120.,
        heading_left: 20.,
        heading_top: 82.,
        scan_offset: (0., 0.),
        stem: "option-group-horizontal",
        context: "horizontal scan",
    },
    HorizontalScanCase {
        left: 90.,
        top: 150.,
        size: 16.,
        stride: 100.,
        heading_left: 100.,
        heading_top: 125.,
        scan_offset: (6., 5.),
        stem: "option-group-horizontal-wide",
        context: "shifted wide scan",
    },
];

/// The authored seven-field layout at one of four vertical shifts.
fn standard_form(shift: f32) -> (PdfDocument, Vec<(TextRect, FieldKind)>) {
    let height = FORM_HEIGHT;
    let width = FORM_WIDTH;
    let mut pdf = text_page(width, height);
    let mut text = "0.8 w ".to_string();
    let mut truth = vec![];
    // Detection does not type a field from its caption. These word-labelled
    // boxes must stay Text; only shapes and currency marks set a type.
    for (i, (label, kind)) in [
        ("Name", FieldKind::Text),
        ("Date", FieldKind::Text),
        ("Amount ($)", FieldKind::Number),
        ("Signature", FieldKind::Text),
    ]
    .into_iter()
    .enumerate()
    {
        let top = 48. + i as f32 * 52. + shift;
        let left = 150. + shift;
        let r = TextRect {
            left,
            top,
            right: 390.,
            bottom: top + 24.,
        };
        truth.push((r, kind));
        text.push_str(&format!(
            "BT /F1 11 Tf 20 {} Td ({label}:) Tj ET {left} {} {} 24 re S ",
            height - top - 16.,
            height - r.bottom,
            r.right - r.left
        ));
    }
    let top = 266. + shift;
    let left = 150. + shift;
    truth.push((
        TextRect {
            left,
            top,
            right: left + 12.,
            bottom: top + 12.,
        },
        FieldKind::Checkbox,
    ));
    text.push_str(&format!(
        "{left} {} 12 12 re S BT /F1 11 Tf {} {} Td (I agree to terms) Tj ET ",
        height - top - 12.,
        left + 26.,
        height - top - 10.
    ));
    let notes_left = 150. + shift;
    let notes_top = 500. + shift;
    let notes_bottom = notes_top + 70.;
    assert!(
        notes_bottom <= height,
        "fixture layout must keep the notes box on the page"
    );
    truth.push((
        TextRect {
            left: notes_left,
            top: notes_top,
            right: 390.,
            bottom: notes_bottom,
        },
        FieldKind::Multiline,
    ));
    text.push_str(&format!(
        "BT /F1 11 Tf 20 {} Td (Notes:) Tj ET {} {} {} 70 re S ",
        height - notes_top - 16.,
        notes_left,
        height - notes_bottom,
        390. - notes_left
    ));
    let line = 333. + shift;
    truth.push((
        TextRect {
            left,
            top: line - 18.,
            right: 390.,
            bottom: line - 1.,
        },
        FieldKind::Text,
    ));
    text.push_str(&format!(
        "{left} {} m 390 {} l S BT /F1 11 Tf 20 {} Td (Quantity:) Tj ET ",
        height - line,
        height - line,
        height - line + 1.
    ));
    // Decorative table, including blank rows, is not ground-truth form input.
    for row in 0..4 {
        for col in 0..3 {
            let x = 25. + col as f32 * 120.;
            let top = 400. + row as f32 * 22.;
            text.push_str(&format!("{x} {} 120 22 re S ", height - top - 22.));
            if row == 0 {
                text.push_str(&format!(
                    "BT /F1 10 Tf {} {} Td (Item) Tj ET ",
                    x + 8.,
                    height - top - 15.
                ));
            }
        }
    }
    set_content(&mut pdf, &text);
    (pdf, truth)
}

/// A native held-out form with square Yes/No controls under a select-one
/// heading and a signature line. The heading must group the squares, while the
/// signature caption must make the line a visual slot.
fn option_group_signature_form() -> (PdfDocument, Vec<(TextRect, FieldKind)>) {
    let (width, height) = (FORM_WIDTH, FORM_HEIGHT);
    let mut pdf = text_page(width, height);
    let mut text = "0.8 w ".to_string();
    let mut truth = vec![];
    let name = TextRect {
        left: 150.,
        top: 50.,
        right: 390.,
        bottom: 74.,
    };
    truth.push((name, FieldKind::Text));
    text.push_str(&format!(
        "BT /F1 11 Tf 20 {} Td (Name:) Tj ET 150 {} 240 24 re S ",
        height - 64.,
        height - name.bottom
    ));
    let notes = TextRect {
        left: 150.,
        top: 105.,
        right: 390.,
        bottom: 175.,
    };
    truth.push((notes, FieldKind::Multiline));
    text.push_str(&format!(
        "BT /F1 11 Tf 20 {} Td (Notes:) Tj ET 150 {} 240 70 re S ",
        height - 121.,
        height - notes.bottom
    ));
    text.push_str(&format!(
        "BT /F1 11 Tf 140 {} Td (Select one:) Tj ET ",
        height - 222.
    ));
    for (top, label) in [(240., "Yes"), (275., "No")] {
        let box_rect = TextRect {
            left: 150.,
            top,
            right: 162.,
            bottom: top + 12.,
        };
        truth.push((box_rect, FieldKind::Radio));
        text.push_str(&format!(
            "150 {} 12 12 re S BT /F1 11 Tf 170 {} Td ({label}) Tj ET ",
            height - top - 12.,
            height - top - 10.
        ));
    }
    let line = 340.;
    truth.push((
        TextRect {
            left: 150.,
            top: line - 18.,
            right: 390.,
            bottom: line - 1.,
        },
        FieldKind::VisualSignature,
    ));
    text.push_str(&format!(
        "150 {} m 390 {} l S BT /F1 11 Tf 20 {} Td (Signature:) Tj ET ",
        height - line,
        height - line,
        height - line + 1.
    ));
    set_content(&mut pdf, &text);
    (pdf, truth)
}

/// A scanned copy of the square Yes/No option form. The scan must preserve
/// both controls and their select-one heading.
fn option_group_scan_case() -> (PathBuf, Vec<(TextRect, FieldKind)>) {
    let (pdf, truth) = option_group_signature_form();
    (
        save_scanned(pdf, FORM_WIDTH, FORM_HEIGHT, "option-group"),
        truth,
    )
}

/// A second scanned square Yes/No form. The options sit in a right-hand
/// column, use larger squares, and have a wider gap than the native layout.
/// The scan image also has a small horizontal and vertical offset. Grouping
/// and box positions must not depend on the native layout or place.
fn option_group_scan_shift_case() -> (PathBuf, Vec<(TextRect, FieldKind)>) {
    let (width, height) = (FORM_WIDTH, FORM_HEIGHT);
    let mut pdf = text_page(width, height);
    let mut text = "0.8 w ".to_string();
    let mut truth = vec![];
    let name = TextRect {
        left: 120.,
        top: 60.,
        right: 360.,
        bottom: 84.,
    };
    truth.push((name, FieldKind::Text));
    text.push_str(&format!(
        "BT /F1 11 Tf 20 {} Td (Name:) Tj ET 120 {} 240 24 re S ",
        height - 74.,
        height - name.bottom
    ));
    let notes = TextRect {
        left: 120.,
        top: 90.,
        right: 360.,
        bottom: 160.,
    };
    truth.push((notes, FieldKind::Multiline));
    text.push_str(&format!(
        "BT /F1 11 Tf 20 {} Td (Notes:) Tj ET 120 {} 240 70 re S ",
        height - 106.,
        height - notes.bottom
    ));
    text.push_str(&format!(
        "BT /F1 11 Tf 210 {} Td (Select one:) Tj ET ",
        height - 180.
    ));
    for (index, label) in ["Yes", "No"].into_iter().enumerate() {
        let top = SHIFTED_OPTION_TOP + index as f32 * SHIFTED_OPTION_GAP;
        let box_rect = TextRect {
            left: SHIFTED_OPTION_LEFT,
            top,
            right: SHIFTED_OPTION_LEFT + SHIFTED_OPTION_SIZE,
            bottom: top + SHIFTED_OPTION_SIZE,
        };
        truth.push((box_rect, FieldKind::Radio));
        text.push_str(&format!(
            "{left} {bottom} {size} {size} re S BT /F1 11 Tf {label_left} {label_top} Td ({label}) Tj ET ",
            left = SHIFTED_OPTION_LEFT,
            bottom = height - box_rect.bottom,
            size = SHIFTED_OPTION_SIZE,
            label_left = SHIFTED_OPTION_LEFT + 20.,
            label_top = height - top - 12.
        ));
    }
    set_content(&mut pdf, &text);
    let (shift_x, shift_y) = SHIFTED_SCAN_OFFSET;
    let path = save_scanned_at(pdf, width, height, shift_x, shift_y, "option-group-shift");
    for (rect, _) in &mut truth {
        rect.left += shift_x;
        rect.right += shift_x;
        rect.top -= shift_y;
        rect.bottom -= shift_y;
    }
    (path, truth)
}

impl HorizontalScanCase {
    /// Build the scanned form. The same select-one heading must group the
    /// options horizontally, and OCR must keep the two short labels apart.
    fn fixture(self) -> (PathBuf, Vec<(TextRect, FieldKind)>) {
        let (width, height) = (FORM_WIDTH, FORM_HEIGHT);
        let mut pdf = text_page(width, height);
        let mut text = "0.8 w ".to_string();
        let mut truth = vec![];
        text.push_str(&format!(
            "BT /F1 11 Tf {} {} Td (Select one:) Tj ET ",
            self.heading_left,
            height - self.heading_top
        ));
        for (index, label) in ["Yes", "No"].into_iter().enumerate() {
            let left = self.left + index as f32 * self.stride;
            let box_rect = TextRect {
                left,
                top: self.top,
                right: left + self.size,
                bottom: self.top + self.size,
            };
            truth.push((box_rect, FieldKind::Radio));
            text.push_str(&format!(
                "{left} {bottom} {size} {size} re S BT /F1 11 Tf {label_left} {label_top} Td ({label}) Tj ET ",
                bottom = height - box_rect.bottom,
                size = self.size,
                label_left = left + self.size + 6.,
                label_top = height - self.top - 10.
            ));
        }
        let notes = TextRect {
            left: self.left,
            top: 500.,
            right: 380.,
            bottom: 570.,
        };
        truth.push((notes, FieldKind::Multiline));
        text.push_str(&format!(
            "BT /F1 11 Tf 20 {} Td (Notes) Tj ET {} {} {} {} re S ",
            height - 512.,
            notes.left,
            height - notes.bottom,
            notes.right - notes.left,
            notes.bottom - notes.top
        ));
        set_content(&mut pdf, &text);
        let path = save_scanned_at(
            pdf,
            width,
            height,
            self.scan_offset.0,
            self.scan_offset.1,
            self.stem,
        );
        for (rect, _) in &mut truth {
            rect.left += self.scan_offset.0;
            rect.right += self.scan_offset.0;
            rect.top -= self.scan_offset.1;
            rect.bottom -= self.scan_offset.1;
        }
        (path, truth)
    }

    /// Check grouping, separate labels, row alignment, box size, gap, and the
    /// authored place after the scan offset.
    fn check(self, fields: &[viewer_core::FormField], truth: &[(TextRect, FieldKind)]) {
        assert_eq!(fields.len(), truth.len(), "{}: {fields:#?}", self.context);
        assert_yes_no_square_group(fields, self.context);
        assert_option_boxes_match(fields, truth, self.context);
        let mut radios = fields
            .iter()
            .filter(|field| field.spec.kind == FieldKind::Radio)
            .collect::<Vec<_>>();
        radios.sort_by(|a, b| a.spec.rect.left.total_cmp(&b.spec.rect.left));
        assert!(
            (radios[0].spec.rect.top - radios[1].spec.rect.top).abs() <= 1.5,
            "{}: the side-by-side options must share one row: {radios:#?}",
            self.context
        );
        assert!(
            radios[1].spec.rect.left - radios[0].spec.rect.right >= 8.,
            "{}: the side-by-side options must keep a horizontal gap: {radios:#?}",
            self.context
        );
        assert!(
            radios[0].spec.rect.right - radios[0].spec.rect.left >= self.size - 2.,
            "{}: the squares must keep the authored size: {radios:#?}",
            self.context
        );
        let expected_left = self.left + self.scan_offset.0;
        let expected_top = self.top - self.scan_offset.1;
        assert!(
            (radios[0].spec.rect.left - expected_left).abs() <= 1.5
                && (radios[0].spec.rect.top - expected_top).abs() <= 1.5,
            "{}: the first option must keep the authored place plus the scan offset: {radios:#?}",
            self.context
        );
        assert_eq!(radios[0].spec.label, "Yes", "{radios:#?}");
        assert_eq!(radios[1].spec.label, "No", "{radios:#?}");
    }
}

/// A scanned page that stores the form sideways and uses `/Rotate`, pads it
/// and uses `/CropBox`, or does both, so the visible page is still the standard
/// layout.
fn scan_transform_case(index: usize) -> (PathBuf, Vec<(TextRect, FieldKind)>) {
    let (source, truth) = standard_form(0.);
    let pix = source
        .load_page(0)
        .unwrap()
        .to_pixmap(
            &Matrix::new_scale(3., 3.),
            &Colorspace::device_rgb(),
            false,
            false,
        )
        .unwrap();
    let image = Image::from_pixmap(&pix).unwrap();
    let (size, content, rotate, crop, stem) = match index {
        146 => (
            (FORM_HEIGHT, FORM_WIDTH),
            format!("q 0 {FORM_WIDTH} -{FORM_HEIGHT} 0 {FORM_HEIGHT} 0 cm /Scan Do Q"),
            90,
            None,
            "rotated-clockwise",
        ),
        147 => (
            (FORM_HEIGHT, FORM_WIDTH),
            format!("q 0 -{FORM_WIDTH} {FORM_HEIGHT} 0 0 {FORM_WIDTH} cm /Scan Do Q"),
            270,
            None,
            "rotated-counterclockwise",
        ),
        148 => (
            (
                FORM_WIDTH + CROP_MARGIN * 2.,
                FORM_HEIGHT + CROP_MARGIN * 2.,
            ),
            format!("q {FORM_WIDTH} 0 0 {FORM_HEIGHT} {CROP_MARGIN} {CROP_MARGIN} cm /Scan Do Q"),
            0,
            Some(format!(
                "[{CROP_MARGIN} {CROP_MARGIN} {} {}]",
                CROP_MARGIN + FORM_WIDTH,
                CROP_MARGIN + FORM_HEIGHT
            )),
            "crop-box",
        ),
        150 => (
            (
                FORM_HEIGHT + CROP_MARGIN * 2.,
                FORM_WIDTH + CROP_MARGIN * 2.,
            ),
            format!(
                "q 0 {FORM_WIDTH} -{FORM_HEIGHT} 0 {} {CROP_MARGIN} cm /Scan Do Q",
                FORM_HEIGHT + CROP_MARGIN
            ),
            90,
            Some(format!(
                "[{CROP_MARGIN} {CROP_MARGIN} {} {}]",
                CROP_MARGIN + FORM_HEIGHT,
                CROP_MARGIN + FORM_WIDTH
            )),
            "rotated-crop-box",
        ),
        _ => unreachable!("only the rotated and cropped held-out cases"),
    };
    let mut scan = PdfDocument::new();
    scan.new_page(size).unwrap();
    let image = scan.add_image(&image).unwrap();
    let mut x = scan.new_dict().unwrap();
    x.dict_put("Scan", image).unwrap();
    let mut resources = scan.new_dict().unwrap();
    resources.dict_put("XObject", x).unwrap();
    let stream = scan
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).unwrap(),
            None,
            false,
        )
        .unwrap();
    let rotated = scan.new_int(rotate).unwrap();
    let cropped = crop.map(|crop| scan.new_object_from_str(&crop).unwrap());
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    page.dict_put("Contents", stream).unwrap();
    if rotate != 0 {
        page.dict_put("Rotate", rotated).unwrap();
    }
    if let Some(cropped) = cropped {
        page.dict_put("CropBox", cropped).unwrap();
    }
    let path = temp_pdf(&format!("held-out-{stem}"));
    scan.save(path.to_str().unwrap()).unwrap();
    (path, truth)
}

fn fixture(index: usize) -> (PathBuf, Vec<(TextRect, FieldKind)>) {
    if index == 144 {
        let (path, truth, _) = weak_caption_scan_case();
        return (path, truth);
    }
    if index == 145 {
        let (path, truth, _) = weak_caption_radio_scan_case();
        return (path, truth);
    }
    if (146..=148).contains(&index) || index == 150 {
        return scan_transform_case(index);
    }
    if index == 149 {
        let (pdf, truth) = option_group_signature_form();
        let path = temp_pdf("held-out-option-group-signature");
        pdf.save(path.to_str().unwrap()).unwrap();
        return (path, truth);
    }
    if index == 151 {
        return option_group_scan_case();
    }
    if index == 152 {
        return option_group_scan_shift_case();
    }
    if index == 153 {
        return HORIZONTAL_SCAN_CASES[0].fixture();
    }
    if index == 154 {
        return HORIZONTAL_SCAN_CASES[1].fixture();
    }

    let (category, shift) = fixture_parameters(index);
    let (mut pdf, mut truth) = standard_form(shift as f32);
    if category != 0 {
        let pix = pdf
            .load_page(0)
            .unwrap()
            .to_pixmap(
                &Matrix::new_scale(3., 3.),
                &Colorspace::device_rgb(),
                false,
                false,
            )
            .unwrap();
        let (w, h) = (pix.width() as usize, pix.height() as usize);
        let angle = match category {
            2 => 2.25_f32.to_radians(),
            3 => (-3_f32).to_radians(),
            _ => 0.,
        };
        let (s, c) = angle.sin_cos();
        let mut rgb = vec![255; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 - w as f32 / 2., y as f32 - h as f32 / 2.);
                let sx = (c * dx + s * dy + w as f32 / 2.).round() as i32;
                let sy = (-s * dx + c * dy + h as f32 / 2.).round() as i32;
                if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                    let value =
                        pix.samples()[sy as usize * pix.stride() as usize + sx as usize * 3];
                    let value = if category == 4 {
                        (166. + f32::from(value) * 0.32) as u8
                    } else {
                        value
                    };
                    rgb[(y * w + x) * 3..(y * w + x) * 3 + 3].fill(value);
                }
            }
        }
        let mut encoded = vec![];
        {
            let mut encoder = png::Encoder::new(&mut encoded, w as u32, h as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&rgb)
                .unwrap();
        }
        let image = Image::from_bytes(&encoded).unwrap();
        let mut scan = PdfDocument::new();
        scan.new_page((FORM_WIDTH, FORM_HEIGHT)).unwrap();
        let image = scan.add_image(&image).unwrap();
        let mut x = scan.new_dict().unwrap();
        x.dict_put("Scan", image).unwrap();
        let mut resources = scan.new_dict().unwrap();
        resources.dict_put("XObject", x).unwrap();
        let mut content = format!("q {FORM_WIDTH} 0 0 {FORM_HEIGHT} 0 0 cm /Scan Do Q ");
        if category == 5 {
            let font = scan
                .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
                .unwrap();
            let font = scan.add_object(&font).unwrap();
            let mut fonts = scan.new_dict().unwrap();
            fonts.dict_put("F1", font).unwrap();
            resources.dict_put("Font", fonts).unwrap();
            content.push_str("BT /F1 10 Tf 20 600 Td (Scan copy) Tj ET");
        }
        let stream = scan
            .add_stream(
                &Buffer::from_bytes(content.as_bytes()).unwrap(),
                None,
                false,
            )
            .unwrap();
        let mut p = scan.find_page(0).unwrap();
        p.dict_put("Resources", resources).unwrap();
        p.dict_put("Contents", stream).unwrap();
        pdf = scan;
        for (r, _) in &mut truth {
            *r = transform(*r, angle, FORM_WIDTH / 2., FORM_HEIGHT / 2.);
        }
    }
    // Rust tests run in parallel in one process, so a pid and case index
    // are not unique across test functions.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "pdfree-qualification-{}-{index}-{stamp}.pdf",
        std::process::id()
    ));
    assert!(!path.exists());
    pdf.save(path.to_str().unwrap()).unwrap();
    (path, truth)
}

#[test]
fn held_out_fixture_layouts_do_not_collide_with_development_cases() {
    let development = (0..120)
        .map(fixture_parameters)
        .collect::<std::collections::HashSet<_>>();
    let reserved = (120..144)
        .map(fixture_parameters)
        .collect::<std::collections::HashSet<_>>();
    assert!(
        development.is_disjoint(&reserved),
        "reserved fixtures must vary layout parameters independently"
    );
}

/// Write a hollow PDF circle with four Bezier curves. The scan raster pass
/// sees a round control with no dark corners.
fn write_circle(text: &mut String, r: TextRect, height: f32) {
    let cx = (r.left + r.right) / 2.;
    let cy = height - (r.top + r.bottom) / 2.;
    let radius = (r.right - r.left) / 2.;
    let (left, right) = (cx - radius, cx + radius);
    let (top, bottom) = (cy + radius, cy - radius);
    let k = 0.552_284_8 * radius;
    let (xr, xl, yt, yb) = (cx + k, cx - k, cy + k, cy - k);
    text.push_str(&format!(
        "{cx:.4} {top:.4} m {xr:.4} {top:.4} {right:.4} {yt:.4} {right:.4} {cy:.4} c \
         {right:.4} {yb:.4} {xr:.4} {bottom:.4} {cx:.4} {bottom:.4} c \
         {xl:.4} {bottom:.4} {left:.4} {yb:.4} {left:.4} {cy:.4} c \
         {left:.4} {yt:.4} {xl:.4} {top:.4} {cx:.4} {top:.4} c S "
    ));
}

/// Render one authored page into a scanned image on a new PDF page.
fn save_scanned(pdf: PdfDocument, width: f32, height: f32, stem: &str) -> PathBuf {
    save_scanned_at(pdf, width, height, 0., 0., stem)
}

/// Render a scanned page with the image shifted by `x` and `y` points.
fn save_scanned_at(
    pdf: PdfDocument,
    width: f32,
    height: f32,
    offset_x: f32,
    offset_y: f32,
    stem: &str,
) -> PathBuf {
    let pix = pdf
        .load_page(0)
        .unwrap()
        .to_pixmap(
            &Matrix::new_scale(3., 3.),
            &Colorspace::device_rgb(),
            false,
            false,
        )
        .unwrap();
    let image = Image::from_pixmap(&pix).unwrap();
    let mut scan = PdfDocument::new();
    scan.new_page((width, height)).unwrap();
    let image = scan.add_image(&image).unwrap();
    let mut xobjects = scan.new_dict().unwrap();
    xobjects.dict_put("Scan", image).unwrap();
    let mut scan_resources = scan.new_dict().unwrap();
    scan_resources.dict_put("XObject", xobjects).unwrap();
    let content = format!("q {width} 0 0 {height} {offset_x} {offset_y} cm /Scan Do Q ");
    let stream = scan
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).unwrap(),
            None,
            false,
        )
        .unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Resources", scan_resources).unwrap();
    page.dict_put("Contents", stream).unwrap();
    let path = temp_pdf(&format!("held-out-{stem}"));
    scan.save(path.to_str().unwrap()).unwrap();
    path
}

/// A unique temporary PDF path for one generated fixture.
fn temp_pdf(stem: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("pdfree-{stem}-{}-{stamp}.pdf", std::process::id()));
    assert!(!path.exists());
    path
}

fn remove_temp_pdf(path: &Path) {
    let mut last_error = None;
    for _ in 0..40 {
        match std::fs::remove_file(path) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error)
                if error.kind() == std::io::ErrorKind::PermissionDenied
                    || error.raw_os_error() == Some(32) =>
            {
                last_error = Some(error);
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => panic!("could not remove test PDF {}: {error}", path.display()),
        }
    }
    panic!(
        "could not remove test PDF {} after waiting for its handle to close: {}",
        path.display(),
        last_error.expect("at least one removal attempt failed")
    );
}

/// A one-page PDF with a Helvetica `F1` font and page resources.
fn text_page(width: f32, height: f32) -> PdfDocument {
    let mut pdf = PdfDocument::new();
    pdf.new_page((width, height)).unwrap();
    let font = pdf
        .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        .unwrap();
    let font = pdf.add_object(&font).unwrap();
    let mut fonts = pdf.new_dict().unwrap();
    fonts.dict_put("F1", font).unwrap();
    let mut resources = pdf.new_dict().unwrap();
    resources.dict_put("Font", fonts).unwrap();
    let mut page = pdf.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    pdf
}

/// Attach one content stream to the first page.
fn set_content(pdf: &mut PdfDocument, text: &str) {
    let stream = pdf
        .add_stream(&Buffer::from_bytes(text.as_bytes()).unwrap(), None, false)
        .unwrap();
    let mut page = pdf.find_page(0).unwrap();
    page.dict_put("Contents", stream).unwrap();
}

/// A held-out scan of the weak-caption rule. A 12 pt checkbox sits beside a
/// long consent sentence and stays a review checkbox. A 20 pt decorative
/// square under weak prose must not become a field.
fn weak_caption_scan_case() -> (PathBuf, Vec<(TextRect, FieldKind)>, TextRect) {
    let (width, height) = (440., 620.);
    let mut pdf = text_page(width, height);
    let mut text = "0.8 w ".to_string();
    let mut truth = vec![];

    let checkbox = TextRect {
        left: 40.,
        top: 120.,
        right: 52.,
        bottom: 132.,
    };
    truth.push((checkbox, FieldKind::Checkbox));
    text.push_str(&format!(
        "{} {} 12 12 re S BT /F1 8 Tf 64 {} Td (I agree to the terms and conditions in this privacy notice and consent to data use.) Tj ET ",
        checkbox.left,
        height - checkbox.bottom,
        height - checkbox.top - 9.
    ));

    // Weak prose over a larger square. The square is decorative.
    text.push_str(&format!(
        "BT /F1 10 Tf 160 {} Td (The following space is for office use only.) Tj ET ",
        height - 220.
    ));
    let decorative = TextRect {
        left: 250.,
        top: 260.,
        right: 270.,
        bottom: 280.,
    };
    text.push_str(&format!(
        "{} {} {} {} re S ",
        decorative.left,
        height - decorative.bottom,
        decorative.right - decorative.left,
        decorative.bottom - decorative.top
    ));

    let notes = TextRect {
        left: 160.,
        top: 500.,
        right: 420.,
        bottom: 570.,
    };
    truth.push((notes, FieldKind::Multiline));
    text.push_str(&format!(
        "BT /F1 11 Tf 20 {} Td (Notes) Tj ET {} {} {} {} re S ",
        height - 512.,
        notes.left,
        height - notes.bottom,
        notes.right - notes.left,
        notes.bottom - notes.top
    ));

    set_content(&mut pdf, &text);
    let path = save_scanned(pdf, width, height, "weak-caption");
    (path, truth, decorative)
}

/// A held-out scan of radio circles under a weak caption. Two hollow circles
/// with weak option captions form one group and stay in review. A larger
/// hollow circle under weak prose must stay decorative.
fn weak_caption_radio_scan_case() -> (PathBuf, Vec<(TextRect, FieldKind)>, TextRect) {
    let (width, height) = (440., 620.);
    let mut pdf = text_page(width, height);
    let mut text = "1.2 w ".to_string();
    let mut truth = vec![];

    // A weak group caption must not name or hide the two option controls.
    text.push_str(&format!(
        "BT /F1 9 Tf 40 {} Td (The following selections are for office use only.) Tj ET ",
        height - 105.
    ));
    for (label, top) in [("Answer", 145.), ("Entry", 185.)] {
        let circle = TextRect {
            left: 40.,
            top,
            right: 54.,
            bottom: top + 14.,
        };
        truth.push((circle, FieldKind::Radio));
        write_circle(&mut text, circle, height);
        text.push_str(&format!(
            "BT /F1 11 Tf 64 {} Td ({label}) Tj ET ",
            height - top - 10.
        ));
    }

    // A larger hollow circle under weak prose is decorative.
    text.push_str(&format!(
        "BT /F1 10 Tf 160 {} Td (The following space is for office use only.) Tj ET ",
        height - 265.
    ));
    let decorative = TextRect {
        left: 260.,
        top: 300.,
        right: 280.,
        bottom: 320.,
    };
    write_circle(&mut text, decorative, height);

    let notes = TextRect {
        left: 160.,
        top: 500.,
        right: 420.,
        bottom: 570.,
    };
    truth.push((notes, FieldKind::Multiline));
    text.push_str(&format!(
        "BT /F1 11 Tf 20 {} Td (Notes) Tj ET {} {} {} {} re S ",
        height - 512.,
        notes.left,
        height - notes.bottom,
        notes.right - notes.left,
        notes.bottom - notes.top
    ));

    set_content(&mut pdf, &text);
    let path = save_scanned(pdf, width, height, "weak-caption-radios");
    (path, truth, decorative)
}

fn detect_page(path: &Path, page: usize) -> Vec<viewer_core::FormField> {
    let e = Engine::spawn(1);
    e.open(1, 1, path.to_path_buf());
    loop {
        if matches!(
            e.events.recv_timeout(Duration::from_secs(30)).unwrap(),
            Event::Opened { .. }
        ) {
            break;
        }
    }
    assert!(e.detect_fields(1, 0, 1, 2, vec![page]));
    let mut revision = 0;
    loop {
        match e.events.recv_timeout(Duration::from_secs(90)).unwrap() {
            Event::Changed { revision: r, .. } => revision = r,
            Event::DetectionDone { .. } => break,
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    e.form_pages(1, revision, vec![page]);
    loop {
        if let Event::Forms { fields, .. } = e.events.recv_timeout(Duration::from_secs(30)).unwrap()
        {
            break fields;
        }
    }
}

fn two_row_variant() -> PathBuf {
    let (width, height) = (500., 360.);
    let mut pdf = text_page(width, height);
    let mut text = "0.8 w ".to_string();
    for (label, x) in [("Name", 190.), ("Notes", 350.)] {
        text.push_str(&format!(
            "BT /F1 11 Tf {x} {} Td ({label}) Tj ET ",
            height - 32. - 12.
        ));
    }
    for (row, top, row_height) in [(1, 60., 22.), (2, 100., 30.)] {
        text.push_str(&format!(
            "BT /F1 11 Tf 20 {} Td (Member {row}) Tj ET ",
            height - top - 16.
        ));
        for (left, right) in [(160., 280.), (300., 420.)] {
            text.push_str(&format!(
                "{left} {} {} {row_height} re S ",
                height - top - row_height,
                right - left
            ));
        }
    }
    // A one-column table with numbered row labels is still a table.
    text.push_str(&format!(
        "BT /F1 11 Tf 200 {} Td (Amount) Tj ET ",
        height - 150. - 12.
    ));
    for (row, top) in [(1, 170.), (2, 200.)] {
        text.push_str(&format!(
            "BT /F1 11 Tf 20 {} Td (Row {row}) Tj ET {left} {} 110 22 re S ",
            height - top - 16.,
            height - top - 22.,
            left = 160.
        ));
    }
    // Two ordinary stacked answers with different captions stay ungrouped.
    text.push_str(&format!(
        "BT /F1 11 Tf 200 {} Td (Phone) Tj ET ",
        height - 245. - 12.
    ));
    for (label, top) in [("Home", 265.), ("Work", 290.)] {
        text.push_str(&format!(
            "BT /F1 11 Tf 20 {} Td ({label}) Tj ET 160 {} 110 22 re S ",
            height - top - 16.,
            height - top - 22.
        ));
    }
    set_content(&mut pdf, &text);
    let path = temp_pdf("two-row");
    pdf.save(path.to_str().unwrap()).unwrap();
    path
}

fn assert_yes_no_square_group(fields: &[viewer_core::FormField], context: &str) {
    let radios = fields
        .iter()
        .filter(|field| field.spec.kind == FieldKind::Radio)
        .collect::<Vec<_>>();
    assert_eq!(radios.len(), 2, "{context}: {fields:#?}");
    assert_eq!(radios[0].spec.group, radios[1].spec.group);
    assert!(!radios[0].spec.group.is_empty());
    assert!(
        radios.iter().all(|field| field.spec.review),
        "{context}: square option members must stay in review: {fields:#?}"
    );
    for label in ["Yes", "No"] {
        assert!(
            radios.iter().any(|field| field.spec.label == label),
            "{context}: missing square option {label}: {fields:#?}"
        );
    }
}

/// Every expected radio box must keep its place within 1.5 points.
#[track_caller]
fn assert_option_boxes_match(
    fields: &[viewer_core::FormField],
    truth: &[(TextRect, FieldKind)],
    context: &str,
) {
    for (rect, kind) in truth.iter().filter(|(_, kind)| *kind == FieldKind::Radio) {
        let field = fields
            .iter()
            .find(|field| field.spec.kind == *kind && iou(field.spec.rect, *rect) >= 0.85)
            .unwrap_or_else(|| panic!("{context} option box moved: {rect:?}: {fields:#?}"));
        for (edge, got, want) in [
            ("left", field.spec.rect.left, rect.left),
            ("top", field.spec.rect.top, rect.top),
            ("right", field.spec.rect.right, rect.right),
            ("bottom", field.spec.rect.bottom, rect.bottom),
        ] {
            assert!(
                (got - want).abs() <= 1.5,
                "{context} option {edge} moved by {:.2} pt: {field:#?}",
                (got - want).abs()
            );
        }
    }
}

fn iou(a: TextRect, b: TextRect) -> f32 {
    let i = (a.right.min(b.right) - a.left.max(b.left)).max(0.)
        * (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0.);
    i / ((a.right - a.left) * (a.bottom - a.top) + (b.right - b.left) * (b.bottom - b.top) - i)
        .max(1.)
}

/// A separate layout for the tall-cell and body-text cases. The tables have
/// unequal row heights, and one tall cell stands alone with a centered row
/// label. The body-text frame must stay empty.
fn layout_variant(
    scanned: bool,
) -> (
    PathBuf,
    Vec<(TextRect, FieldKind)>,
    TextRect,
    TextRect,
    TextRect,
) {
    let (width, height) = (600., 700.);
    let mut pdf = text_page(width, height);
    let mut text = "0.8 w ".to_string();
    let mut truth = vec![];
    let write_text = |text: &mut String, value: &str, x: f32, top: f32| {
        text.push_str(&format!(
            "BT /F1 11 Tf {x} {} Td ({value}) Tj ET ",
            height - top - 11.
        ));
    };
    let write_box = |text: &mut String, r: TextRect| {
        text.push_str(&format!(
            "{} {} {} {} re S ",
            r.left,
            height - r.bottom,
            r.right - r.left,
            r.bottom - r.top
        ));
    };

    // A two-column table with rows of 34, 48, and 62 points. The row labels
    // sit at each row's vertical center.
    write_text(&mut text, "Item", 190., 32.);
    write_text(&mut text, "Notes", 350., 32.);
    let columns = [(160., 280.), (300., 420.)];
    let rows = [(60., 34.), (94., 48.), (142., 62.)];
    for (index, (top, row_height)) in rows.iter().copied().enumerate() {
        write_text(
            &mut text,
            &format!("Member {}", index + 1),
            20.,
            top + (row_height - 14.) / 2.,
        );
        for (left, right) in columns {
            let r = TextRect {
                left,
                top,
                right,
                bottom: top + row_height,
            };
            write_box(&mut text, r);
            truth.push((r, FieldKind::Multiline));
        }
    }

    // A large labelled frame with body text inside is a page section, not an
    // answer area. It has no ground-truth field.
    write_text(&mut text, "Notes", 20., 230.);
    let body = TextRect {
        left: 160.,
        top: 250.,
        right: 420.,
        bottom: 350.,
    };
    write_box(&mut text, body);
    write_text(&mut text, "Body text is not an answer area.", 180., 275.);

    // One tall cell with a column header and a centered row label.
    write_text(&mut text, "Description", 210., 390.);
    let single = TextRect {
        left: 160.,
        top: 410.,
        right: 420.,
        bottom: 490.,
    };
    write_box(&mut text, single);
    write_text(&mut text, "Member 1", 20., 442.);
    truth.push((single, FieldKind::Multiline));

    // A tall notes box outside a table.
    write_text(&mut text, "Notes", 20., 520.);
    let notes = TextRect {
        left: 160.,
        top: 540.,
        right: 420.,
        bottom: 620.,
    };
    write_box(&mut text, notes);
    truth.push((notes, FieldKind::Multiline));

    set_content(&mut pdf, &text);
    let path = if scanned {
        save_scanned(pdf, width, height, "layout")
    } else {
        let path = temp_pdf("held-out-layout");
        pdf.save(path.to_str().unwrap()).unwrap();
        path
    };
    (path, truth, body, single, notes)
}

#[test]
fn held_out_two_row_table_cells_keep_row_and_column_labels() {
    let path = two_row_variant();
    let fields = detect_page(&path, 0);
    assert_eq!(fields.len(), 8, "{fields:#?}");
    for row in 1..=2 {
        for column in ["Name", "Notes"] {
            let label = format!("Member {row} · {column}");
            assert!(
                fields.iter().any(|field| field.spec.label == label),
                "missing two-column {label}: {fields:#?}"
            );
        }
        let label = format!("Row {row} · Amount");
        assert!(
            fields.iter().any(|field| field.spec.label == label),
            "missing one-column {label}: {fields:#?}"
        );
    }
    assert!(
        fields
            .iter()
            .filter(|field| field.spec.rect.top >= 260.)
            .all(|field| viewer_core::sections::split(&field.spec.label).is_none()),
        "ordinary answers must stay ungrouped: {fields:#?}"
    );
    assert!(
        fields
            .iter()
            .all(|field| matches!(field.spec.kind, FieldKind::Text | FieldKind::Multiline)),
        "a table cell must not take another type: {fields:#?}"
    );
    remove_temp_pdf(&path);
}

#[test]
fn operating_agreement_capital_rows_are_grouped() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/operating-agreement-flat.pdf");
    let fields = detect_page(&path, 5);
    let capital = fields
        .iter()
        .filter(|field| {
            viewer_core::sections::split(&field.spec.label).is_some_and(|(row, column)| {
                row.starts_with("Contribution ") && matches!(column, "Description" | "Amount")
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(capital.len(), 18, "{capital:#?}");
    for row in 1..=9 {
        for column in ["Description", "Amount"] {
            let label = format!("Contribution {row} · {column}");
            assert!(
                capital.iter().any(|field| field.spec.label == label),
                "missing {label}: {capital:#?}"
            );
        }
    }
    assert!(
        capital.iter().all(|field| !field.spec.review),
        "named capital rows must not need review: {capital:#?}"
    );
    assert!(
        capital
            .iter()
            .filter(|field| field.spec.label.ends_with("· Amount"))
            .all(|field| field.spec.kind == FieldKind::Number),
        "amount rows must keep Number: {capital:#?}"
    );
    let inline = fields
        .iter()
        .find(|field| field.spec.label == "CAPITAL CONTRIBUTIONS")
        .expect("the inline total keeps the section name");
    assert!(inline.spec.review, "the inline total must stay in review");
}

#[test]
fn held_out_tall_cells_and_body_text_are_classified() {
    for scanned in [false, true] {
        assert_layout_variant(scanned);
    }
}

fn assert_layout_variant(scanned: bool) {
    let (path, truth, body, single, notes) = layout_variant(scanned);
    let e = Engine::spawn(1);
    e.open(1, 1, path.clone());
    loop {
        if matches!(
            e.events.recv_timeout(Duration::from_secs(30)).unwrap(),
            Event::Opened { .. }
        ) {
            break;
        }
    }
    assert!(e.detect_fields(1, 0, 1, 2, vec![0]));
    let mut revision = 0;
    loop {
        match e.events.recv_timeout(Duration::from_secs(90)).unwrap() {
            Event::Changed { revision: r, .. } => revision = r,
            Event::DetectionDone { .. } => break,
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    e.form_pages(1, revision, vec![0]);
    let fields = loop {
        if let Event::Forms { fields, .. } = e.events.recv_timeout(Duration::from_secs(30)).unwrap()
        {
            break fields;
        }
    };
    assert_eq!(
        fields.len(),
        truth.len(),
        "extra or missing fields (scanned={scanned}): {fields:#?}"
    );
    let field_at = |r: TextRect| {
        fields
            .iter()
            .find(|field| iou(field.spec.rect, r) >= 0.5)
            .unwrap_or_else(|| panic!("missing {r:?} (scanned={scanned}): {fields:#?}"))
    };
    for row in 0..3 {
        let member = format!("Member {}", row + 1);
        let left = field_at(truth[row * 2].0);
        let right = field_at(truth[row * 2 + 1].0);
        assert!(
            left.spec.label.contains(&member),
            "the left table cell lost its row label (scanned={scanned}): {left:#?}"
        );
        assert!(
            right.spec.label.contains(&member) && right.spec.label.contains("Notes"),
            "the right table cell lost its row or column label (scanned={scanned}): {right:#?}"
        );
    }
    let mut used = std::collections::HashSet::new();
    for (r, kind) in &truth {
        let best = fields
            .iter()
            .enumerate()
            .filter(|(index, _)| !used.contains(index))
            .map(|(index, field)| (index, iou(field.spec.rect, *r)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let (index, score) = best.expect("a detected field");
        assert!(score >= 0.5, "missing {r:?}: {fields:#?}");
        used.insert(index);
        assert_eq!(
            fields[index].spec.kind, *kind,
            "wrong type for {r:?} (scanned={scanned}): {fields:#?}"
        );
    }
    let single_field = fields
        .iter()
        .find(|field| iou(field.spec.rect, single) >= 0.5)
        .expect("the single tall cell");
    let single_label = single_field.spec.label.to_ascii_lowercase();
    assert!(
        single_label.contains("member") && single_label.contains("description"),
        "the centered row label and column header must name the single cell (scanned={scanned}): {single_field:#?}"
    );
    let notes_field = fields
        .iter()
        .find(|field| iou(field.spec.rect, notes) >= 0.5)
        .expect("the tall notes box");
    assert_eq!(
        notes_field.spec.label, "Notes",
        "the tall notes box must keep its label (scanned={scanned}): {notes_field:#?}"
    );
    assert!(
        !fields.iter().any(|field| iou(field.spec.rect, body) >= 0.5),
        "the body-text frame became a field (scanned={scanned}): {fields:#?}"
    );
    drop(e);
    remove_temp_pdf(&path);
}

#[test]
fn held_out_scan_keeps_a_small_weak_caption_checkbox_only() {
    let (path, truth, decorative) = weak_caption_scan_case();
    let fields = detect_page(&path, 0);
    assert_eq!(fields.len(), truth.len(), "{fields:#?}");
    let checkbox = fields
        .iter()
        .find(|field| field.spec.kind == FieldKind::Checkbox)
        .unwrap_or_else(|| panic!("the small consent checkbox is missing: {fields:#?}"));
    assert!(
        checkbox.spec.review,
        "a weak caption must stay in review: {checkbox:#?}"
    );
    let label = checkbox.spec.label.to_ascii_lowercase();
    assert!(
        label.contains("agree") || label.contains("terms"),
        "the side sentence must name the checkbox: {checkbox:#?}"
    );
    assert!(
        !fields
            .iter()
            .any(|field| iou(field.spec.rect, decorative) >= 0.3),
        "the decorative square became a field: {fields:#?}"
    );
    remove_temp_pdf(&path);
}

#[test]
fn held_out_scan_keeps_radio_circles_under_a_weak_caption() {
    let (path, truth, decorative) = weak_caption_radio_scan_case();
    let fields = detect_page(&path, 0);
    assert_eq!(fields.len(), truth.len(), "{fields:#?}");
    let radios = fields
        .iter()
        .filter(|field| field.spec.kind == FieldKind::Radio)
        .collect::<Vec<_>>();
    assert_eq!(radios.len(), 2, "{fields:#?}");
    assert!(
        radios.iter().all(|field| !field.spec.group.is_empty()),
        "both circles must keep one radio group: {fields:#?}"
    );
    assert_eq!(
        radios[0].spec.group, radios[1].spec.group,
        "the two circles must share a group: {fields:#?}"
    );
    for label in ["Answer", "Entry"] {
        assert!(
            radios.iter().any(|field| field.spec.label == label),
            "missing weak radio caption {label}: {fields:#?}"
        );
    }
    assert!(
        radios.iter().all(|field| field.spec.review),
        "weak radio captions must stay in review: {fields:#?}"
    );
    assert!(
        !fields
            .iter()
            .any(|field| iou(field.spec.rect, decorative) >= 0.3),
        "the decorative circle became a field: {fields:#?}"
    );
    remove_temp_pdf(&path);
}

#[test]
fn held_out_scan_keeps_square_yes_no_option_group() {
    let (path, truth) = fixture(151);
    let fields = detect_page(&path, 0);
    assert_eq!(fields.len(), truth.len(), "{fields:#?}");
    assert_yes_no_square_group(&fields, "scanned");
    assert_option_boxes_match(&fields, &truth, "scanned");
    remove_temp_pdf(&path);
}

#[test]
fn held_out_shifted_scan_keeps_new_square_option_layout() {
    let (path, truth) = fixture(152);
    let fields = detect_page(&path, 0);
    assert_eq!(fields.len(), truth.len(), "{fields:#?}");
    assert_yes_no_square_group(&fields, "shifted scan");
    let mut radios = fields
        .iter()
        .filter(|field| field.spec.kind == FieldKind::Radio)
        .collect::<Vec<_>>();
    radios.sort_by(|a, b| a.spec.rect.top.total_cmp(&b.spec.rect.top));
    assert!(
        (radios[0].spec.rect.left - radios[1].spec.rect.left).abs() <= 1.5,
        "the shifted options must stay in one column: {radios:#?}"
    );
    assert!(
        radios[1].spec.rect.top - radios[0].spec.rect.top >= 24.,
        "the shifted options must keep their wider gap: {radios:#?}"
    );
    let expected_left = SHIFTED_OPTION_LEFT + SHIFTED_SCAN_OFFSET.0;
    let expected_top = SHIFTED_OPTION_TOP - SHIFTED_SCAN_OFFSET.1;
    assert!(
        (radios[0].spec.rect.left - expected_left).abs() <= 1.5
            && (radios[0].spec.rect.top - expected_top).abs() <= 1.5,
        "the first option must keep the authored place plus the scan offset: {radios:#?}"
    );
    assert_eq!(radios[0].spec.label, "Yes", "{radios:#?}");
    assert_eq!(radios[1].spec.label, "No", "{radios:#?}");
    assert!(
        (radios[0].spec.rect.left - radios[1].spec.rect.left).abs() <= 1.5,
        "the shifted options must stay in one column: {radios:#?}"
    );
    assert!(
        radios[1].spec.rect.top - radios[0].spec.rect.top >= 24.,
        "the shifted options must keep their wider gap: {radios:#?}"
    );
    assert_option_boxes_match(&fields, &truth, "shifted");
    remove_temp_pdf(&path);
}

#[test]
fn held_out_horizontal_scan_keeps_side_by_side_option_group() {
    let (path, truth) = fixture(153);
    let fields = detect_page(&path, 0);
    HORIZONTAL_SCAN_CASES[0].check(&fields, &truth);
    remove_temp_pdf(&path);
}

#[test]
fn held_out_shifted_wide_scan_keeps_side_by_side_option_group() {
    let (path, truth) = fixture(154);
    let fields = detect_page(&path, 0);
    HORIZONTAL_SCAN_CASES[1].check(&fields, &truth);
    remove_temp_pdf(&path);
}

#[test]
fn held_out_square_option_group_and_signature_are_marked() {
    let (path, truth) = fixture(149);
    let fields = detect_page(&path, 0);
    assert_eq!(fields.len(), truth.len(), "{fields:#?}");
    assert_yes_no_square_group(&fields, "native");
    let signature = fields
        .iter()
        .find(|field| field.spec.kind == FieldKind::VisualSignature)
        .unwrap_or_else(|| panic!("the signature line is missing: {fields:#?}"));
    assert_eq!(signature.spec.label, "Signature");
    remove_temp_pdf(&path);
}

#[test]
fn held_out_rotated_and_cropped_scans_keep_every_box_in_place() {
    for index in [146, 147, 148, 150] {
        let (path, truth) = fixture(index);
        let native = PdfDocument::open(path.to_str().unwrap()).unwrap();
        let page = native.load_pdf_page(0).unwrap();
        let bounds = page.bounds().unwrap();
        let rotation = page.rotation().unwrap();
        let expected_rotation = match index {
            146 | 150 => 90,
            147 => 270,
            _ => 0,
        };
        assert_eq!(rotation, expected_rotation, "case {index}: page rotation");
        assert!(
            (bounds.width() - FORM_WIDTH).abs() < 0.01
                && (bounds.height() - FORM_HEIGHT).abs() < 0.01,
            "case {index}: the visible page must be the standard form size: {}x{}",
            bounds.width(),
            bounds.height()
        );
        if matches!(index, 148 | 150) {
            let (media_width, media_height) = if index == 150 {
                (FORM_HEIGHT, FORM_WIDTH)
            } else {
                (FORM_WIDTH, FORM_HEIGHT)
            };
            let media = page.media_box().unwrap();
            assert!(
                (media.width() - (media_width + CROP_MARGIN * 2.)).abs() < 0.01
                    && (media.height() - (media_height + CROP_MARGIN * 2.)).abs() < 0.01,
                "case {index}: the MediaBox must hold the margins: {}x{}",
                media.width(),
                media.height()
            );
            let crop = page.crop_box().unwrap();
            if index == 148 {
                assert!(
                    (crop.x0 - CROP_MARGIN).abs() < 0.01
                        && (crop.y0 - CROP_MARGIN).abs() < 0.01
                        && (crop.x1 - (CROP_MARGIN + FORM_WIDTH)).abs() < 0.01
                        && (crop.y1 - (CROP_MARGIN + FORM_HEIGHT)).abs() < 0.01,
                    "case {index}: the CropBox must trim the margins: ({}, {}, {}, {})",
                    crop.x0,
                    crop.y0,
                    crop.x1,
                    crop.y1
                );
            } else {
                assert!(
                    (crop.x0 - CROP_MARGIN).abs() < 0.01
                        && (crop.y1 - (media.height() - CROP_MARGIN)).abs() < 0.01
                        && (crop.width() - FORM_WIDTH).abs() < 0.01
                        && (crop.height() - FORM_HEIGHT).abs() < 0.01,
                    "case {index}: the rotated CropBox must keep its 50-point offset and form size: ({}, {}, {}, {})",
                    crop.x0,
                    crop.y0,
                    crop.x1,
                    crop.y1
                );
            }
        }
        drop(page);
        drop(native);

        let fields = detect_page(&path, 0);
        assert_eq!(fields.len(), truth.len(), "case {index}: {fields:#?}");
        for (rect, kind) in &truth {
            let best = fields
                .iter()
                .max_by(|a, b| iou(a.spec.rect, *rect).total_cmp(&iou(b.spec.rect, *rect)))
                .expect("a detected field");
            assert!(
                iou(best.spec.rect, *rect) >= 0.85,
                "case {index}: the box for {rect:?} moved: {best:#?}"
            );
            for (edge, got, want) in [
                ("left", best.spec.rect.left, rect.left),
                ("top", best.spec.rect.top, rect.top),
                ("right", best.spec.rect.right, rect.right),
                ("bottom", best.spec.rect.bottom, rect.bottom),
            ] {
                assert!(
                    (got - want).abs() <= 1.5,
                    "case {index}: the {edge} edge moved by {:.2} pt: {best:#?}",
                    (got - want).abs()
                );
            }
            assert_eq!(best.spec.kind, *kind, "case {index}: {best:#?}");
        }
        remove_temp_pdf(&path);
    }
}

#[test]
fn held_out_english_forms_meet_detection_precision_and_recall_gate() {
    let mut true_positive = 0;
    let mut predicted = 0;
    let mut expected = 0;
    let mut high = 0;
    let mut high_correct = 0;
    let mut correct_types = 0;
    let mut checkbox_expected = 0;
    let mut checkbox_matched = 0;
    let mut checkbox_extra = 0;
    let mut radio_expected = 0;
    let mut radio_matched = 0;
    let mut radio_extra = 0;
    let mut cases = vec![];
    let development = std::env::var("PDFREE_FORM_DEVELOPMENT_CASES").ok();
    let indices = development
        .as_ref()
        .map(|s| {
            s.split(',')
                .map(|v| v.parse::<usize>().unwrap())
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| (120..155).collect());
    for index in indices.iter().copied() {
        let (path, truth) = fixture(index);
        let e = Engine::spawn(1);
        e.open(1, 1, path.clone());
        loop {
            if matches!(
                e.events.recv_timeout(Duration::from_secs(30)).unwrap(),
                Event::Opened { .. }
            ) {
                break;
            }
        }
        assert!(e.detect_fields(1, 0, 1, 2, vec![0]));
        let mut revision = 0;
        loop {
            match e.events.recv_timeout(Duration::from_secs(90)).unwrap() {
                Event::Changed { revision: r, .. } => revision = r,
                Event::DetectionDone { .. } => break,
                Event::FileError { message, .. } => panic!("case {index}: {message}"),
                _ => {}
            }
        }
        e.form_pages(1, revision, vec![0]);
        let fields = loop {
            if let Event::Forms { fields, .. } =
                e.events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                break fields;
            }
        };
        let mut used = std::collections::HashSet::new();
        let mut matched = 0;
        let mut typed = 0;
        checkbox_expected += truth
            .iter()
            .filter(|(_, kind)| *kind == FieldKind::Checkbox)
            .count();
        radio_expected += truth
            .iter()
            .filter(|(_, kind)| *kind == FieldKind::Radio)
            .count();
        for field in &fields {
            let best = truth
                .iter()
                .enumerate()
                .filter(|(i, _)| !used.contains(i))
                .map(|(i, (r, k))| (i, *k, iou(field.spec.rect, *r)))
                .max_by(|a, b| a.2.total_cmp(&b.2));
            let is_high = field.detection.as_ref().is_some_and(|c| c.score >= 0.9);
            if is_high {
                high += 1;
            }
            let mut matched_kind = None;
            if let Some((i, kind, score)) = best
                && score >= 0.5
            {
                used.insert(i);
                matched += 1;
                matched_kind = Some(kind);
                if field.spec.kind == kind {
                    typed += 1;
                }
                if is_high {
                    high_correct += 1;
                }
            }
            if field.spec.kind == FieldKind::Checkbox {
                if matched_kind == Some(FieldKind::Checkbox) {
                    checkbox_matched += 1;
                } else {
                    checkbox_extra += 1;
                }
            }
            if field.spec.kind == FieldKind::Radio {
                if matched_kind == Some(FieldKind::Radio) {
                    radio_matched += 1;
                } else {
                    radio_extra += 1;
                }
            }
        }
        let notes_index = truth
            .iter()
            .position(|(_, kind)| *kind == FieldKind::Multiline)
            .expect("the tall notes box");
        let notes_field = fields
            .iter()
            .find(|field| iou(field.spec.rect, truth[notes_index].0) >= 0.5)
            .unwrap_or_else(|| {
                panic!("case {index}: the tall notes box was not detected: {fields:#?}")
            });
        assert_eq!(
            notes_field.spec.kind,
            FieldKind::Multiline,
            "case {index}: the tall notes box lost its type: {fields:#?}"
        );
        if (146..=150).contains(&index) {
            assert_eq!(
                fields.len(),
                truth.len(),
                "case {index}: detected field count differs from ground truth: {fields:#?}"
            );
            assert_eq!(
                matched,
                truth.len(),
                "case {index}: not every expected field was detected: {fields:#?}"
            );
            assert_eq!(
                typed,
                truth.len(),
                "case {index}: not every detected field has its expected kind: {fields:#?}"
            );
        }
        true_positive += matched;
        correct_types += typed;
        predicted += fields.len();
        expected += truth.len();
        let category = match index {
            144 => "weak_caption_checkbox_scan",
            145 => "weak_caption_radio_scan",
            146 => "rotated_clockwise_scan",
            147 => "rotated_counterclockwise_scan",
            148 => "crop_box_scan",
            149 => "square_option_group_signature",
            150 => "rotated_crop_box_scan",
            151 => "square_option_group_scan",
            152 => "shifted_square_option_group_scan",
            153 => "horizontal_square_option_group_scan",
            154 => "shifted_wide_square_option_group_scan",
            _ => [
                "native",
                "scan",
                "skew_clockwise",
                "skew_counterclockwise",
                "low_contrast",
                "mixed",
            ][index % 6],
        };
        cases.push(serde_json::json!({"case":index,"category":category,"expected":truth.len(),"predicted":fields.len(),"matched":matched,"correct_types":typed,"detections":fields.iter().map(|f|serde_json::json!({"label":f.spec.label,"kind":format!("{:?}",f.spec.kind),"rect":[f.spec.rect.left,f.spec.rect.top,f.spec.rect.right,f.spec.rect.bottom],"score":f.detection.as_ref().map(|c|c.score)})).collect::<Vec<_>>()}));
        drop(e);
        remove_temp_pdf(&path);
    }
    let precision = true_positive as f64 / predicted.max(1) as f64;
    let recall = true_positive as f64 / expected.max(1) as f64;
    let high_precision = high_correct as f64 / high.max(1) as f64;
    let type_accuracy = correct_types as f64 / true_positive.max(1) as f64;
    let report = serde_json::json!({"dataset":if development.is_some(){"development"}else{"held_out"},"forms":indices.len(),"fields":expected,"matched":true_positive,"predicted":predicted,"precision":precision,"recall":recall,"high_confidence_precision":high_precision,"type_accuracy":type_accuracy,"checkboxes":{"expected":checkbox_expected,"matched":checkbox_matched,"extra":checkbox_extra},"radios":{"expected":radio_expected,"matched":radio_matched,"extra":radio_extra},"cases":cases});
    println!("{report}");
    if let Some(folder) = std::env::var_os("PDFREE_FORM_EVIDENCE_DIR") {
        let folder = PathBuf::from(folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("detection-quality.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .unwrap();
    }
    assert!(
        precision >= 0.9 && recall >= 0.8 && high_precision >= 0.95 && type_accuracy >= 0.9,
        "detection quality gate failed: {report}"
    );
    assert_eq!(
        checkbox_matched, checkbox_expected,
        "checkbox recall gate failed: {report}"
    );
    assert_eq!(checkbox_extra, 0, "extra checkboxes: {report}");
    assert_eq!(
        radio_matched, radio_expected,
        "radio recall gate failed: {report}"
    );
    assert_eq!(radio_extra, 0, "extra radios: {report}");
}

/// A born-digital government form can draw its checkboxes as tiny bitmap
/// images rather than vector or glyph boxes. A checkbox-sized image is a
/// control candidate, not artwork; bigger artwork stays blocked. Regression
/// coverage for a Washington formation filing whose only two controls were
/// missed because every embedded image was excluded as artwork.
#[test]
fn checkbox_sized_bitmap_image_is_detected() {
    let (width, height) = (440., 620.);
    let mut pdf = PdfDocument::new();
    pdf.new_page((width, height)).unwrap();
    let font = pdf
        .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        .unwrap();
    let font = pdf.add_object(&font).unwrap();
    let mut fonts = pdf.new_dict().unwrap();
    fonts.dict_put("F1", font).unwrap();
    // A 44 by 44 pixel hollow square placed 11 pt wide: the resolution a
    // born-digital form uses for a checkbox bitmap.
    let mut pix = mupdf::Pixmap::new_with_w_h(&Colorspace::device_gray(), 44, 44, false).unwrap();
    let stride = pix.stride() as usize;
    let components = pix.n() as usize;
    let samples = pix.samples_mut();
    samples.fill(255);
    for y in 0..44usize {
        for x in 0..44usize {
            if !(3..41).contains(&x) || !(3..41).contains(&y) {
                samples[y * stride + x * components] = 0;
            }
        }
    }
    let image = Image::from_pixmap(&pix).unwrap();
    let image = pdf.add_image(&image).unwrap();
    let mut xobjects = pdf.new_dict().unwrap();
    xobjects.dict_put("Im1", image).unwrap();
    let mut resources = pdf.new_dict().unwrap();
    resources.dict_put("Font", fonts).unwrap();
    resources.dict_put("XObject", xobjects).unwrap();
    let mut page = pdf.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    drop(page);
    // The bitmap box at (40,120)-(51,131) with its caption on the same line.
    let text = format!(
        "q 11 0 0 11 40 {} cm /Im1 Do Q BT /F1 9 Tf 58 {} Td (I agree to the terms.) Tj ET ",
        height - 131.,
        height - 128.
    );
    set_content(&mut pdf, &text);
    let path = temp_pdf("bitmap-checkbox");
    pdf.save(path.to_str().unwrap()).unwrap();
    drop(pdf);

    let fields = detect_page(&path, 0);
    remove_temp_pdf(&path);
    assert_eq!(fields.len(), 1, "{fields:#?}");
    let field = &fields[0];
    assert_eq!(field.spec.kind, FieldKind::Checkbox, "{field:#?}");
    let want = TextRect {
        left: 40.,
        top: 120.,
        right: 51.,
        bottom: 131.,
    };
    assert!(
        iou(field.spec.rect, want) >= 0.5,
        "the checkbox should sit on the bitmap: {field:#?}"
    );
}

/// A dense prose cover page has no form controls. Letter fragments merging
/// across tight line gaps must not pair into phantom checkbox blobs.
/// Regression coverage for a filing cover letter that produced four false
/// checkboxes in its headings, bullets, and body text.
#[test]
fn dense_prose_page_produces_no_false_positive_boxes() {
    let (width, height) = (612., 792.);
    let mut pdf = text_page(width, height);
    let mut text = String::new();
    // Tightly leaded small text: descenders and ascenders of adjacent lines
    // nearly touch in the raster, the ink geometry behind the phantom boxes.
    let lines = [
        "The Business Entity Name you have chosen is Example Holdings LLC.",
        "If your entity is a profit corporation, limited liability company,",
        "or limited partnership, you are required to file an annual report.",
        "1. File an Annual Report online quickly and easily. You will receive",
        "a notice when the report is due. If your entity is a nonprofit you",
        "may qualify for a fee exemption. Review the requirements carefully.",
        "IMPORTANT: the registered agent must maintain a physical address.",
    ];
    for block in 0..5 {
        for (row, line) in lines.iter().enumerate() {
            let y = height - 56. - block as f32 * 108. - row as f32 * 10.;
            text.push_str(&format!("BT /F1 8 Tf 56 {y} Td ({line}) Tj ET "));
        }
    }
    set_content(&mut pdf, &text);
    let path = temp_pdf("dense-prose");
    pdf.save(path.to_str().unwrap()).unwrap();
    drop(pdf);

    let fields = detect_page(&path, 0);
    remove_temp_pdf(&path);
    assert!(
        fields.is_empty(),
        "dense prose without controls must produce no fields: {fields:#?}"
    );
}

#[test]
fn solid_bitmap_bullet_is_not_a_checkbox() {
    let (width, height) = (440., 620.);
    let mut pdf = PdfDocument::new();
    pdf.new_page((width, height)).unwrap();
    let font = pdf
        .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        .unwrap();
    let font = pdf.add_object(&font).unwrap();
    let mut fonts = pdf.new_dict().unwrap();
    fonts.dict_put("F1", font).unwrap();
    // A solid black square bitmap: a bullet in a styled list. Its fill is
    // indistinguishable from a marked checkbox inside the raster pass, so
    // size alone cannot exempt it from the artwork block.
    let mut pix = mupdf::Pixmap::new_with_w_h(&Colorspace::device_gray(), 44, 44, false).unwrap();
    pix.samples_mut().fill(0);
    let image = Image::from_pixmap(&pix).unwrap();
    let image = pdf.add_image(&image).unwrap();
    let mut xobjects = pdf.new_dict().unwrap();
    xobjects.dict_put("Im1", image).unwrap();
    let mut resources = pdf.new_dict().unwrap();
    resources.dict_put("Font", fonts).unwrap();
    resources.dict_put("XObject", xobjects).unwrap();
    let mut page = pdf.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    drop(page);
    let text = format!(
        "q 11 0 0 11 40 {} cm /Im1 Do Q BT /F1 9 Tf 58 {} Td (Email address for notices) Tj ET ",
        height - 131.,
        height - 128.
    );
    set_content(&mut pdf, &text);
    let path = temp_pdf("bitmap-bullet");
    pdf.save(path.to_str().unwrap()).unwrap();
    drop(pdf);

    let fields = detect_page(&path, 0);
    remove_temp_pdf(&path);
    assert!(
        fields.is_empty(),
        "a solid bitmap bullet is artwork, not a marked checkbox: {fields:#?}"
    );
}

#[test]
fn scan_with_ocr_text_layer_keeps_its_checkbox() {
    let (width, height) = (440., 620.);
    // The source layout: one vector checkbox with a caption beside it.
    let mut source = text_page(width, height);
    let layout = format!(
        "60 {} 12 12 re S BT /F1 9 Tf 80 {} Td (Yes, keep me informed) Tj ET ",
        height - 132.,
        height - 129.
    );
    set_content(&mut source, &layout);
    // Scan it: render the page and embed the raster as a page-covering image.
    let pix = source
        .load_page(0)
        .unwrap()
        .to_pixmap(
            &Matrix::new_scale(3., 3.),
            &Colorspace::device_rgb(),
            false,
            false,
        )
        .unwrap();
    drop(source);
    let image = Image::from_pixmap(&pix).unwrap();
    let mut scan = PdfDocument::new();
    scan.new_page((width, height)).unwrap();
    let font = scan
        .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        .unwrap();
    let font = scan.add_object(&font).unwrap();
    let mut fonts = scan.new_dict().unwrap();
    fonts.dict_put("F1", font).unwrap();
    let image = scan.add_image(&image).unwrap();
    let mut xobjects = scan.new_dict().unwrap();
    xobjects.dict_put("Scan", image).unwrap();
    let mut resources = scan.new_dict().unwrap();
    resources.dict_put("Font", fonts).unwrap();
    resources.dict_put("XObject", xobjects).unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    drop(page);
    // The invisible OCR text layer a scan service adds. It misreads the box
    // as the token "[]"; masking that estimate would erase the scanned box
    // strokes underneath.
    let content = format!(
        "q {width} 0 0 {height} 0 0 cm /Scan Do Q \
         BT /F1 10 Tf 3 Tr 61 {} Td ([]) Tj ET \
         BT /F1 9 Tf 3 Tr 80 {} Td (Yes, keep me informed) Tj ET ",
        height - 129.,
        height - 129.
    );
    let stream = scan
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).unwrap(),
            None,
            false,
        )
        .unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Contents", stream).unwrap();
    drop(page);
    let path = temp_pdf("scan-ocr-layer");
    scan.save(path.to_str().unwrap()).unwrap();
    drop(scan);

    let fields = detect_page(&path, 0);
    remove_temp_pdf(&path);
    let boxes = fields
        .iter()
        .filter(|f| matches!(f.spec.kind, FieldKind::Checkbox))
        .count();
    assert_eq!(
        boxes, 1,
        "the scanned checkbox must survive its OCR text layer: {fields:#?}"
    );
}

/// Some scanners and PDF optimizers store one scanned page as several image
/// tiles rather than a single page-covering image. No tile alone covers the
/// page, so single-image scan detection misses the page and the text-ink
/// mask erases scanned control strokes under OCR-layer words.
#[test]
fn tiled_scan_with_ocr_text_layer_keeps_its_checkbox() {
    let (width, height) = (440., 620.);
    let scale = 3.;
    let (tile_w, tile_h) = ((width * scale) as i32, (height * scale / 2.) as i32);
    // The scan ink: a hollow checkbox in the top half of the page, drawn
    // straight into tile pixels. Box outline at PDF (60,488)-(72,500).
    let mut top =
        mupdf::Pixmap::new_with_w_h(&Colorspace::device_gray(), tile_w, tile_h, false).unwrap();
    top.clear_with(255).unwrap();
    // PDF y 488-500 is 120-132 pt below the visual page top: rows 360-396.
    // Columns 180-216, stroke width 3 px like a 1 pt pen at this scale.
    for col in 180..216 {
        for row in [360, 361, 362, 393, 394, 395] {
            top.set_pixel(col, row, mupdf::Pixel::gray(0)).unwrap();
        }
    }
    for row in 360..396 {
        for col in [180, 181, 182, 213, 214, 215] {
            top.set_pixel(col, row, mupdf::Pixel::gray(0)).unwrap();
        }
    }
    let mut bottom =
        mupdf::Pixmap::new_with_w_h(&Colorspace::device_gray(), tile_w, tile_h, false).unwrap();
    bottom.clear_with(255).unwrap();
    let top_image = Image::from_pixmap(&top).unwrap();
    let bottom_image = Image::from_pixmap(&bottom).unwrap();

    let mut scan = PdfDocument::new();
    scan.new_page((width, height)).unwrap();
    let font = scan
        .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        .unwrap();
    let font = scan.add_object(&font).unwrap();
    let mut fonts = scan.new_dict().unwrap();
    fonts.dict_put("F1", font).unwrap();
    let top_image = scan.add_image(&top_image).unwrap();
    let bottom_image = scan.add_image(&bottom_image).unwrap();
    let mut xobjects = scan.new_dict().unwrap();
    xobjects.dict_put("ScanTop", top_image).unwrap();
    xobjects.dict_put("ScanBottom", bottom_image).unwrap();
    let mut resources = scan.new_dict().unwrap();
    resources.dict_put("Font", fonts).unwrap();
    resources.dict_put("XObject", xobjects).unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    drop(page);
    // Two tiles reassemble the page. The invisible OCR text layer carries an
    // alphanumeric token beside the box: its estimate overlaps the box's
    // right edge enough for masking to erode the stroke, but little enough
    // that word blocking does not apply.
    let half = height / 2.;
    let content = format!(
        "q {width} 0 0 {half} 0 {half} cm /ScanTop Do Q \
         q {width} 0 0 {half} 0 0 cm /ScanBottom Do Q \
         BT /F1 10 Tf 3 Tr 71 {} Td (Off) Tj ET \
         BT /F1 9 Tf 3 Tr 80 {} Td (Yes, keep me informed) Tj ET ",
        height - 131.,
        height - 129.
    );
    let stream = scan
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).unwrap(),
            None,
            false,
        )
        .unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Contents", stream).unwrap();
    drop(page);
    let path = temp_pdf("scan-tiled-ocr-layer");
    scan.save(path.to_str().unwrap()).unwrap();
    drop(scan);

    let fields = detect_page(&path, 0);
    remove_temp_pdf(&path);
    let boxes = fields
        .iter()
        .filter(|f| matches!(f.spec.kind, FieldKind::Checkbox))
        .count();
    assert_eq!(
        boxes, 1,
        "a tiled scan is still a scan: the checkbox must survive its OCR text layer: {fields:#?}"
    );
}

/// Strip-encoded scans cut one page into full-width bands too small for any
/// per-image size cutoff. The bands are still scan content: coverage must
/// add up across all of them, and they must not be blocked as artwork.
#[test]
fn strip_scan_with_ocr_text_layer_keeps_its_checkbox() {
    let (width, height) = (440., 480.);
    let scale = 3.;
    let strips = 8usize;
    let strip_pt = height / strips as f32;
    let (strip_w, strip_h) = ((width * scale) as i32, (strip_pt * scale) as i32);
    let mut images = Vec::new();
    for index in 0..strips {
        let mut pix =
            mupdf::Pixmap::new_with_w_h(&Colorspace::device_gray(), strip_w, strip_h, false)
                .unwrap();
        pix.clear_with(255).unwrap();
        if index == 1 {
            // The scan ink: a hollow checkbox at PDF (60,370)-(72,382), inside
            // the second strip from the top. Strip-local rows 114-150.
            for col in 180..216 {
                for row in [114, 115, 116, 147, 148, 149] {
                    pix.set_pixel(col, row, mupdf::Pixel::gray(0)).unwrap();
                }
            }
            for row in 114..150 {
                for col in [180, 181, 182, 213, 214, 215] {
                    pix.set_pixel(col, row, mupdf::Pixel::gray(0)).unwrap();
                }
            }
        }
        images.push(Image::from_pixmap(&pix).unwrap());
    }

    let mut scan = PdfDocument::new();
    scan.new_page((width, height)).unwrap();
    let font = scan
        .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        .unwrap();
    let font = scan.add_object(&font).unwrap();
    let mut fonts = scan.new_dict().unwrap();
    fonts.dict_put("F1", font).unwrap();
    let mut xobjects = scan.new_dict().unwrap();
    for (index, image) in images.iter().enumerate() {
        let image = scan.add_image(image).unwrap();
        xobjects
            .dict_put(format!("Strip{index}").as_str(), image)
            .unwrap();
    }
    let mut resources = scan.new_dict().unwrap();
    resources.dict_put("Font", fonts).unwrap();
    resources.dict_put("XObject", xobjects).unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    drop(page);
    // Strip 0 is the visual top of the page; each image maps onto its band.
    // The invisible OCR text layer carries an alphanumeric token whose
    // estimate overlaps the box's right edge, plus the option caption.
    let mut content = String::new();
    for index in 0..strips {
        let bottom = height - strip_pt * (index + 1) as f32;
        content.push_str(&format!(
            "q {width} 0 0 {strip_pt} 0 {bottom} cm /Strip{index} Do Q "
        ));
    }
    content.push_str(
        "BT /F1 10 Tf 3 Tr 71 373 Td (Off) Tj ET \
         BT /F1 9 Tf 3 Tr 90 375 Td (Yes, keep me informed) Tj ET ",
    );
    let stream = scan
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).unwrap(),
            None,
            false,
        )
        .unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Contents", stream).unwrap();
    drop(page);
    let path = temp_pdf("scan-strips-ocr-layer");
    scan.save(path.to_str().unwrap()).unwrap();
    drop(scan);

    let fields = detect_page(&path, 0);
    remove_temp_pdf(&path);
    let boxes = fields
        .iter()
        .filter(|f| matches!(f.spec.kind, FieldKind::Checkbox))
        .count();
    assert_eq!(
        boxes, 1,
        "a strip-encoded scan is still a scan: the checkbox must survive: {fields:#?}"
    );
}

/// Some producers draw the same scan strip twice. The repeat adds no
/// coverage, but it occupies the same band as the kept copy. Blocking that
/// repeat as artwork would hide every control in the band.
#[test]
fn duplicated_scan_strip_keeps_its_checkbox() {
    let (width, height) = (440., 480.);
    let scale = 3.;
    let strips = 8usize;
    let strip_pt = height / strips as f32;
    let (strip_w, strip_h) = ((width * scale) as i32, (strip_pt * scale) as i32);
    let mut images = Vec::new();
    for index in 0..strips {
        let mut pix =
            mupdf::Pixmap::new_with_w_h(&Colorspace::device_gray(), strip_w, strip_h, false)
                .unwrap();
        pix.clear_with(255).unwrap();
        if index == 1 {
            for col in 180..216 {
                for row in [114, 115, 116, 147, 148, 149] {
                    pix.set_pixel(col, row, mupdf::Pixel::gray(0)).unwrap();
                }
            }
            for row in 114..150 {
                for col in [180, 181, 182, 213, 214, 215] {
                    pix.set_pixel(col, row, mupdf::Pixel::gray(0)).unwrap();
                }
            }
        }
        images.push(Image::from_pixmap(&pix).unwrap());
    }

    let mut scan = PdfDocument::new();
    scan.new_page((width, height)).unwrap();
    let font = scan
        .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        .unwrap();
    let font = scan.add_object(&font).unwrap();
    let mut fonts = scan.new_dict().unwrap();
    fonts.dict_put("F1", font).unwrap();
    let mut xobjects = scan.new_dict().unwrap();
    for (index, image) in images.iter().enumerate() {
        let image = scan.add_image(image).unwrap();
        xobjects
            .dict_put(format!("Strip{index}").as_str(), image)
            .unwrap();
    }
    let mut resources = scan.new_dict().unwrap();
    resources.dict_put("Font", fonts).unwrap();
    resources.dict_put("XObject", xobjects).unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    drop(page);
    let mut content = String::new();
    for index in 0..strips {
        let bottom = height - strip_pt * (index + 1) as f32;
        content.push_str(&format!(
            "q {width} 0 0 {strip_pt} 0 {bottom} cm /Strip{index} Do Q "
        ));
    }
    // Draw the checkbox strip a second time on top of itself.
    let checkbox_bottom = height - strip_pt * 2.;
    content.push_str(&format!(
        "q {width} 0 0 {strip_pt} 0 {checkbox_bottom} cm /Strip1 Do Q "
    ));
    content.push_str(
        "BT /F1 10 Tf 3 Tr 71 373 Td (Off) Tj ET \
         BT /F1 9 Tf 3 Tr 90 375 Td (Yes, keep me informed) Tj ET ",
    );
    let stream = scan
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).unwrap(),
            None,
            false,
        )
        .unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Contents", stream).unwrap();
    drop(page);
    let path = temp_pdf("scan-duplicated-strip");
    scan.save(path.to_str().unwrap()).unwrap();
    drop(scan);

    let fields = detect_page(&path, 0);
    remove_temp_pdf(&path);
    let boxes = fields
        .iter()
        .filter(|f| matches!(f.spec.kind, FieldKind::Checkbox))
        .count();
    assert_eq!(
        boxes, 1,
        "a duplicated scan strip must not hide the checkbox it contains: {fields:#?}"
    );
}

/// Some producers redraw two adjacent scan strips as one image. That
/// reprint is still scan content: blocking it as artwork would hide every
/// control in the combined band.
#[test]
fn reassembled_scan_strips_keep_their_checkbox() {
    let (width, height) = (440., 480.);
    let scale = 3.;
    let strips = 16usize;
    let strip_pt = height / strips as f32;
    let (strip_w, strip_h) = ((width * scale) as i32, (strip_pt * scale) as i32);
    let mut images = Vec::new();
    for index in 0..strips {
        let mut pix =
            mupdf::Pixmap::new_with_w_h(&Colorspace::device_gray(), strip_w, strip_h, false)
                .unwrap();
        pix.clear_with(255).unwrap();
        if index == 1 {
            // Checkbox at PDF (60,428)-(72,440), inside strip 1. Strip-local
            // rows 30-66 at this scale.
            for col in 180..216 {
                for row in [30, 31, 32, 63, 64, 65] {
                    pix.set_pixel(col, row, mupdf::Pixel::gray(0)).unwrap();
                }
            }
            for row in 30..66 {
                for col in [180, 181, 182, 213, 214, 215] {
                    pix.set_pixel(col, row, mupdf::Pixel::gray(0)).unwrap();
                }
            }
        }
        images.push(Image::from_pixmap(&pix).unwrap());
    }
    let mut combined =
        mupdf::Pixmap::new_with_w_h(&Colorspace::device_gray(), strip_w, strip_h * 2, false)
            .unwrap();
    combined.clear_with(255).unwrap();
    for col in 180..216 {
        for row in [30, 31, 32, 63, 64, 65] {
            combined.set_pixel(col, row, mupdf::Pixel::gray(0)).unwrap();
        }
    }
    for row in 30..66 {
        for col in [180, 181, 182, 213, 214, 215] {
            combined.set_pixel(col, row, mupdf::Pixel::gray(0)).unwrap();
        }
    }

    let mut scan = PdfDocument::new();
    scan.new_page((width, height)).unwrap();
    let font = scan
        .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        .unwrap();
    let font = scan.add_object(&font).unwrap();
    let mut fonts = scan.new_dict().unwrap();
    fonts.dict_put("F1", font).unwrap();
    let mut xobjects = scan.new_dict().unwrap();
    for (index, image) in images.iter().enumerate() {
        let image = scan.add_image(image).unwrap();
        xobjects
            .dict_put(format!("Strip{index}").as_str(), image)
            .unwrap();
    }
    let combined = Image::from_pixmap(&combined).unwrap();
    let combined = scan.add_image(&combined).unwrap();
    xobjects.dict_put("Combined", combined).unwrap();
    let mut resources = scan.new_dict().unwrap();
    resources.dict_put("Font", fonts).unwrap();
    resources.dict_put("XObject", xobjects).unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    drop(page);
    let mut content = String::new();
    for index in 0..strips {
        let bottom = height - strip_pt * (index + 1) as f32;
        content.push_str(&format!(
            "q {width} 0 0 {strip_pt} 0 {bottom} cm /Strip{index} Do Q "
        ));
    }
    // Redraw strips 1 and 2 as one image covering both bands.
    let combined_bottom = height - strip_pt * 3.;
    let combined_height = strip_pt * 2.;
    content.push_str(&format!(
        "q {width} 0 0 {combined_height} 0 {combined_bottom} cm /Combined Do Q "
    ));
    content.push_str(
        "BT /F1 10 Tf 3 Tr 71 431 Td (Off) Tj ET \
         BT /F1 9 Tf 3 Tr 90 433 Td (Yes, keep me informed) Tj ET ",
    );
    let stream = scan
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).unwrap(),
            None,
            false,
        )
        .unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Contents", stream).unwrap();
    drop(page);
    let path = temp_pdf("scan-reassembled-strips");
    scan.save(path.to_str().unwrap()).unwrap();
    drop(scan);

    let fields = detect_page(&path, 0);
    remove_temp_pdf(&path);
    let boxes = fields
        .iter()
        .filter(|f| matches!(f.spec.kind, FieldKind::Checkbox))
        .count();
    assert_eq!(
        boxes, 1,
        "strips redrawn as one image must not hide the checkbox they contain: {fields:#?}"
    );
}
