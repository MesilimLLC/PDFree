use super::*;
use mupdf::{
    Colorspace, Matrix,
    pdf::{Encryption, PdfWriteOptions},
};
use viewer_core::SignatureMark;

fn spec(kind: FieldKind, name: &str, top: f32) -> FieldSpec {
    FieldSpec {
        page: 0,
        name: name.into(),
        label: name.into(),
        kind,
        rect: TextRect {
            left: 40.,
            top,
            right: 260.,
            bottom: top + 35.,
        },
        required: false,
        read_only: false,
        options: vec![],
        group: String::new(),
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    }
}
fn blank() -> PdfDocument {
    let mut d = PdfDocument::new();
    d.new_page((500., 500.)).unwrap();
    d
}
fn bytes(doc: &PdfDocument) -> Vec<u8> {
    let mut b = vec![];
    doc.write_to_with_options(&mut b, crate::files::options())
        .unwrap();
    b
}
fn export(doc: &PdfDocument, name: &str) {
    if let Some(dir) = std::env::var_os("PDFREE_FORM_EVIDENCE_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        doc.save_with_options(
            std::path::Path::new(&dir).join(name).to_str().unwrap(),
            crate::files::options(),
        )
        .unwrap();
    }
}
#[test]
fn a_broken_acroform_still_counts_as_a_form() {
    let mut d = blank();
    assert!(!has_form(&d));
    apply(
        &mut d,
        &FormEdit::Create(vec![spec(FieldKind::Text, "field", 40.)]),
    )
    .unwrap();
    assert!(has_form(&d));
    let mut catalog = root(&d).unwrap();
    catalog.dict_put("AcroForm", d.new_int(1).unwrap()).unwrap();
    assert!(
        has_form(&d),
        "an invalid AcroForm value must still hold the check"
    );
}

#[test]
fn existing_names_include_page_widgets_unlinked_from_the_form_tree() {
    let mut doc = blank();
    apply(
        &mut doc,
        &FormEdit::Create(vec![spec(FieldKind::Text, "orphan_name", 40.)]),
    )
    .unwrap();
    let mut form = root(&doc).unwrap().get_dict("AcroForm").unwrap().unwrap();
    form.dict_put("Fields", doc.new_array().unwrap()).unwrap();
    assert!(objects(&doc).unwrap().is_empty());
    assert!(
        existing_names(&doc)
            .unwrap()
            .contains(&"orphan_name".into())
    );
}

#[test]
fn existing_names_isolates_page_limits_and_unreadable_names() {
    let mut doc = blank();
    doc.new_page((500., 500.)).unwrap();
    doc.new_page((500., 500.)).unwrap();
    let first = spec(FieldKind::Text, "first", 40.);
    let mut second = spec(FieldKind::Text, "second", 40.);
    second.page = 1;
    let mut broken = spec(FieldKind::Text, "broken", 40.);
    broken.page = 2;
    apply(&mut doc, &FormEdit::Create(vec![first, second, broken])).unwrap();
    let broken_id = page(&doc, 2).unwrap().remove(0).id;
    let mut broken = doc.new_indirect(broken_id.field, 0).unwrap();
    broken.dict_put("T", doc.new_int(123).unwrap()).unwrap();
    let mut form = root(&doc).unwrap().get_dict("AcroForm").unwrap().unwrap();
    form.dict_put("Fields", doc.new_array().unwrap()).unwrap();

    // Each page gets its own budget even when names must come from widgets.
    let names = existing_names_with_limit(&doc, 1).unwrap();
    assert!(names.contains(&"first".into()));
    assert!(names.contains(&"second".into()));
}

#[test]
fn multiline_fields_keep_their_flag_and_line_breaks() {
    let mut d = blank();
    let mut notes = spec(FieldKind::Multiline, "notes", 40.);
    notes.rect.bottom = notes.rect.top + 100.;
    let original_bottom = notes.rect.bottom;
    apply(&mut d, &FormEdit::Create(vec![notes])).unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    assert_eq!(f.spec.kind, FieldKind::Multiline);
    let o = d.new_indirect(f.id.field, 0).unwrap();
    assert_ne!(
        integer(&o, "Ff").unwrap() & (1 << 12),
        0,
        "the multiline flag must be set"
    );
    let mut resized = f.spec.clone();
    resized.rect.bottom += 40.;
    apply(
        &mut d,
        &FormEdit::Update {
            id: f.id,
            spec: resized,
        },
    )
    .unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    assert_eq!(f.spec.kind, FieldKind::Multiline);
    assert_eq!(f.spec.rect.bottom, original_bottom + 40.);
    apply(
        &mut d,
        &FormEdit::SetValue {
            id: f.id,
            value: FormValue::Text("First line\nSecond line".into()),
        },
    )
    .unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    assert_eq!(f.value.text(), "First line\nSecond line");
    let content = appearances(&d, f.id)
        .unwrap()
        .into_iter()
        .map(|(_, content)| String::from_utf8_lossy(&content).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(content.contains("First"), "first line missing: {content}");
    assert!(content.contains("Second"), "second line missing: {content}");
    let saved = PdfDocument::from_bytes(&bytes(&d)).unwrap();
    let f = page(&saved, 0).unwrap().remove(0);
    assert_eq!(f.spec.kind, FieldKind::Multiline);
    assert_eq!(f.value.text(), "First line\nSecond line");
    export(&saved, "multiline-field.pdf");
}

#[test]
fn shared_widgets_keep_field_identity_values_and_appearances_across_pages() {
    let mut d = blank();
    d.new_page((500., 500.)).unwrap();
    let first = spec(FieldKind::Text, "first", 40.);
    let mut second = spec(FieldKind::Text, "second", 80.);
    second.page = 1;
    apply(&mut d, &FormEdit::Create(vec![first, second])).unwrap();
    let a = page(&d, 0).unwrap().remove(0);
    let b = page(&d, 1).unwrap().remove(0);
    let mut parent = d
        .new_object_from_str("<< /FT /Tx /T (linked) /DA (/Helv 12 Tf 0 g) >>")
        .unwrap();
    let mut kids = d.new_array().unwrap();
    for id in [a.id, b.id] {
        kids.array_push(d.new_indirect(id.widget, 0).unwrap())
            .unwrap();
    }
    parent.dict_put("Kids", kids).unwrap();
    let parent = d.add_object(&parent).unwrap();
    for id in [a.id, b.id] {
        let mut child = d.new_indirect(id.widget, 0).unwrap();
        for key in ["T", "FT", "V"] {
            child.dict_delete(key).unwrap();
        }
        child
            .dict_put("Parent", parent.try_clone().unwrap())
            .unwrap();
        child.dict_delete("P").unwrap();
    }
    let mut form = root(&d).unwrap().get_dict("AcroForm").unwrap().unwrap();
    let mut fields = d.new_array().unwrap();
    fields.array_push(parent).unwrap();
    form.dict_put("Fields", fields).unwrap();
    let a = page(&d, 0).unwrap().remove(0);
    let b = page(&d, 1).unwrap().remove(0);
    assert_eq!(a.id.field, b.id.field);
    assert_ne!(a.id.widget, b.id.widget);
    assert!(!a.authorable);
    apply(
        &mut d,
        &FormEdit::SetValue {
            id: a.id,
            value: FormValue::Text("Zoë 東京".into()),
        },
    )
    .unwrap();
    for p in 0..2 {
        assert_eq!(page(&d, p).unwrap()[0].value.text(), "Zoë 東京");
        assert!(
            !appearances(&d, page(&d, p).unwrap()[0].id)
                .unwrap()
                .is_empty()
        );
    }
    let saved = PdfDocument::from_bytes(&bytes(&d)).unwrap();
    verify(&d, &saved).unwrap();
    export(&saved, "linked-widgets.pdf");
}
#[test]
fn encrypted_form_filling_is_separate_from_authoring_and_keeps_encryption() {
    let mut d = blank();
    apply(
        &mut d,
        &FormEdit::Create(vec![spec(FieldKind::Text, "restricted", 40.)]),
    )
    .unwrap();
    let mut options = PdfWriteOptions::default();
    options
        .set_encryption(Encryption::Aes256)
        .set_owner_password("owner")
        .set_user_password("reader")
        .set_permissions(Permission::FORM | Permission::PRINT);
    let mut data = vec![];
    d.write_to_with_options(&mut data, options).unwrap();
    let mut encrypted = PdfDocument::from_bytes(&data).unwrap();
    assert!(encrypted.authenticate("reader").unwrap());
    assert!(permissions(&encrypted).contains(Permission::FORM));
    assert!(!permissions(&encrypted).contains(Permission::ANNOTATE));
    let f = page(&encrypted, 0).unwrap().remove(0);
    assert!(f.editable);
    assert!(!f.authorable);
    apply(
        &mut encrypted,
        &FormEdit::SetValue {
            id: f.id,
            value: FormValue::Text("Off".into()),
        },
    )
    .unwrap();
    assert!(
        apply(
            &mut encrypted,
            &FormEdit::Create(vec![spec(FieldKind::Text, "blocked", 90.)])
        )
        .is_err()
    );
    let data = bytes(&encrypted);
    let mut saved = PdfDocument::from_bytes(&data).unwrap();
    assert!(saved.needs_password().unwrap());
    assert!(!saved.authenticate("wrong").unwrap());
    assert!(saved.authenticate("reader").unwrap());
    verify(&encrypted, &saved).unwrap();
    export(&saved, "encrypted-filled.pdf");
}
#[test]
fn scripted_xfa_and_malformed_trees_fail_closed() {
    let mut d = blank();
    apply(
        &mut d,
        &FormEdit::Create(vec![spec(FieldKind::Text, "scripted", 40.)]),
    )
    .unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    let mut o = d.new_indirect(f.id.widget, 0).unwrap();
    o.dict_put(
        "AA",
        d.new_object_from_str("<< /K << /S /JavaScript /JS (app.alert\\(1\\)) >> >>")
            .unwrap(),
    )
    .unwrap();
    assert!(!page(&d, 0).unwrap()[0].editable);
    assert!(
        apply(
            &mut d,
            &FormEdit::SetValue {
                id: f.id,
                value: FormValue::Text("x".into())
            }
        )
        .is_err()
    );
    o.dict_delete("AA").unwrap();
    let mut form = root(&d).unwrap().get_dict("AcroForm").unwrap().unwrap();
    form.dict_put("XFA", d.new_string("unsupported").unwrap())
        .unwrap();
    assert!(ensure_writable(&d).is_err());
    form.dict_delete("XFA").unwrap();
    let mut kids = d.new_array().unwrap();
    kids.array_push(d.new_indirect(f.id.field, 0).unwrap())
        .unwrap();
    o.dict_put("Kids", kids).unwrap();
    assert!(security(&d).is_err());
}
#[test]
fn conversion_preserves_literal_off_and_managed_radio_delete_preserves_tree() {
    let mut d = blank();
    apply(
        &mut d,
        &FormEdit::Create(vec![spec(FieldKind::Text, "literal", 40.)]),
    )
    .unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    apply(
        &mut d,
        &FormEdit::SetValue {
            id: f.id,
            value: FormValue::Text("Off".into()),
        },
    )
    .unwrap();
    let mut date = f.spec;
    date.kind = FieldKind::Date;
    assert!(
        apply(
            &mut d,
            &FormEdit::Update {
                id: f.id,
                spec: date
            }
        )
        .is_err()
    );
    assert_eq!(page(&d, 0).unwrap()[0].value.text(), "Off");
    let mut one = spec(FieldKind::Radio, "one", 100.);
    one.group = "group".into();
    let mut two = one.clone();
    two.name = "two".into();
    two.rect.top += 40.;
    two.rect.bottom += 40.;
    apply(&mut d, &FormEdit::Create(vec![one, two])).unwrap();
    let radio = page(&d, 0)
        .unwrap()
        .into_iter()
        .find(|f| f.spec.kind == FieldKind::Radio)
        .unwrap();
    assert!(radio.authorable);
    let mut moved = radio.spec.clone();
    moved.rect.left += 20.;
    moved.rect.right += 20.;
    apply(
        &mut d,
        &FormEdit::Update {
            id: radio.id,
            spec: moved,
        },
    )
    .unwrap();
    apply(&mut d, &FormEdit::Delete(radio.id)).unwrap();
    assert_eq!(
        page(&d, 0)
            .unwrap()
            .iter()
            .filter(|f| f.spec.kind == FieldKind::Radio)
            .count(),
        1
    );
    verify(&d, &PdfDocument::from_bytes(&bytes(&d)).unwrap()).unwrap();
}
#[test]
fn deleting_a_visual_signature_skips_widget_regeneration() {
    let mut d = blank();
    apply(
        &mut d,
        &FormEdit::Create(vec![
            spec(FieldKind::Text, "text", 40.),
            spec(FieldKind::VisualSignature, "visual", 120.),
        ]),
    )
    .unwrap();
    let fields = page(&d, 0).unwrap();
    let visual = fields
        .iter()
        .find(|f| f.spec.kind == FieldKind::VisualSignature)
        .unwrap();
    let text = fields
        .iter()
        .find(|f| f.spec.kind == FieldKind::Text)
        .unwrap();
    let (page, regenerate) = delete_field(&mut d, visual.id).unwrap();
    assert_eq!(page, 0);
    assert!(!regenerate, "visual signatures need no widget refresh");
    let (_, regenerate) = delete_field(&mut d, text.id).unwrap();
    assert!(regenerate, "a form widget needs an appearance refresh");
    verify(&d, &PdfDocument::from_bytes(&bytes(&d)).unwrap()).unwrap();
}
#[test]
fn every_bundled_signature_font_renders_a_typed_name_and_saves() {
    for font in viewer_core::SignatureFont::ALL {
        let mut d = blank();
        apply(
            &mut d,
            &FormEdit::Create(vec![spec(FieldKind::VisualSignature, "typed", 40.)]),
        )
        .unwrap();
        let f = page(&d, 0)
            .unwrap()
            .into_iter()
            .find(|f| f.spec.name == "typed")
            .unwrap();
        apply(
            &mut d,
            &FormEdit::SetVisualSignature {
                id: f.id,
                mark: SignatureMark::Typed("Michael Anderson".into(), font),
            },
        )
        .unwrap_or_else(|e| panic!("{} failed: {e}", font.family()));
        verify(&d, &PdfDocument::from_bytes(&bytes(&d)).unwrap()).unwrap();
    }
}
#[test]
fn signature_font_indices_round_trip_and_unknown_values_fall_back() {
    for (i, font) in viewer_core::SignatureFont::ALL.into_iter().enumerate() {
        assert_eq!(font.index(), i as i32);
        assert_eq!(viewer_core::SignatureFont::from_index(i as i32), font);
    }
    assert_eq!(
        viewer_core::SignatureFont::from_index(-1),
        viewer_core::SignatureFont::Caveat
    );
    assert_eq!(
        viewer_core::SignatureFont::from_index(99),
        viewer_core::SignatureFont::Caveat
    );
}
#[test]
fn visual_signatures_render_after_crop_rotation_resize_and_round_trip() {
    let mut d = blank();
    let mut p = d.find_page(0).unwrap();
    p.dict_put("CropBox", d.new_object_from_str("[10 20 490 480]").unwrap())
        .unwrap();
    p.dict_put("Rotate", d.new_int(90).unwrap()).unwrap();
    let marks = [
        SignatureMark::Typed("Michael".into(), Default::default()),
        SignatureMark::Strokes(vec![vec![[0.1, 0.8], [0.3, 0.2], [0.6, 0.7], [0.9, 0.3]]]),
    ];
    for (i, mark) in marks.into_iter().enumerate() {
        let s = spec(
            FieldKind::VisualSignature,
            &format!("visual_{i}"),
            40. + i as f32 * 100.,
        );
        apply(&mut d, &FormEdit::Create(vec![s])).unwrap();
        let f = page(&d, 0)
            .unwrap()
            .into_iter()
            .find(|f| f.spec.name == format!("visual_{i}"))
            .unwrap();
        apply(&mut d, &FormEdit::SetVisualSignature { id: f.id, mark }).unwrap();
    }
    let mut png = vec![];
    {
        let mut encoder = png::Encoder::new(&mut png, 40, 20);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[20, 40, 80].repeat(800))
            .unwrap();
    }
    apply(
        &mut d,
        &FormEdit::Create(vec![spec(FieldKind::VisualSignature, "image", 240.)]),
    )
    .unwrap();
    let f = page(&d, 0)
        .unwrap()
        .into_iter()
        .find(|f| f.spec.name == "image")
        .unwrap();
    apply(
        &mut d,
        &FormEdit::SetVisualSignature {
            id: f.id,
            mark: SignatureMark::Image(png),
        },
    )
    .unwrap();
    let saved = PdfDocument::from_bytes(&bytes(&d)).unwrap();
    verify(&d, &saved).unwrap();
    for scale in [1., 2.] {
        let pix = saved
            .load_page(0)
            .unwrap()
            .to_pixmap(
                &Matrix::new_scale(scale, scale),
                &Colorspace::device_rgb(),
                true,
                false,
            )
            .unwrap();
        for f in page(&saved, 0).unwrap() {
            let r = f.spec.rect;
            let mut ink = 0;
            for y in (r.top * scale) as usize..(r.bottom * scale) as usize {
                for x in (r.left * scale) as usize..(r.right * scale) as usize {
                    if pix.samples()[y * pix.stride() as usize + x * 3] < 180 {
                        ink += 1;
                    }
                }
            }
            assert!(ink > 20, "{} did not render at {scale}", f.spec.name);
        }
    }
    export(&saved, "visual-signatures-rotated.pdf");
}

#[test]
fn authoring_read_only_on_a_populated_field_keeps_its_value() {
    let mut d = blank();
    apply(
        &mut d,
        &FormEdit::Create(vec![spec(FieldKind::Text, "filled", 40.)]),
    )
    .unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    apply(
        &mut d,
        &FormEdit::SetValue {
            id: f.id,
            value: FormValue::Text("Keep me".into()),
        },
    )
    .unwrap();
    let mut s = f.spec;
    s.read_only = true;
    apply(&mut d, &FormEdit::Update { id: f.id, spec: s }).unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    assert_eq!(f.value.text(), "Keep me");
    assert!(!f.editable);
    verify(&d, &PdfDocument::from_bytes(&bytes(&d)).unwrap()).unwrap();
}
#[test]
fn imported_or_locked_radio_groups_cannot_gain_new_members() {
    let mut d = blank();
    let mut s = spec(FieldKind::Radio, "first", 40.);
    s.group = "existing".into();
    apply(&mut d, &FormEdit::Create(vec![s.clone()])).unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    let mut group = d.new_indirect(f.id.field, 0).unwrap();
    group.dict_delete("PDFreeManaged").unwrap();
    s.name = "second".into();
    assert!(apply(&mut d, &FormEdit::Create(vec![s])).is_err());
}

#[test]
fn locked_visual_marks_and_digital_widgets_cannot_be_edited() {
    let mut d = blank();
    apply(
        &mut d,
        &FormEdit::Create(vec![
            spec(FieldKind::VisualSignature, "visual", 40.),
            spec(FieldKind::DigitalSignature, "digital", 100.),
        ]),
    )
    .unwrap();
    for f in page(&d, 0).unwrap() {
        let mut widget = d.new_indirect(f.id.widget, 0).unwrap();
        widget
            .dict_put("F", d.new_int(4 | 128 | 512).unwrap())
            .unwrap();
    }
    let fields = page(&d, 0).unwrap();
    for f in &fields {
        assert!(!f.editable && !f.authorable, "locked {}", f.spec.name);
    }
    let visual = fields
        .iter()
        .find(|f| f.spec.kind == FieldKind::VisualSignature)
        .unwrap();
    assert!(
        apply(
            &mut d,
            &FormEdit::SetVisualSignature {
                id: visual.id,
                mark: SignatureMark::Typed("Blocked".into(), Default::default())
            }
        )
        .is_err()
    );
    assert!(apply(&mut d, &FormEdit::Delete(visual.id)).is_err());
}
#[test]
fn list_selection_indices_are_unique_and_sorted_in_option_order() {
    let mut d = blank();
    let mut s = spec(FieldKind::List, "list", 40.);
    s.options = vec!["Red".into(), "Green".into(), "Blue".into()];
    apply(&mut d, &FormEdit::Create(vec![s])).unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    apply(
        &mut d,
        &FormEdit::SetValue {
            id: f.id,
            value: FormValue::Selection(vec!["Red".into()]),
        },
    )
    .unwrap();
    let before = appearances(&d, f.id).unwrap();
    apply(
        &mut d,
        &FormEdit::SetValue {
            id: f.id,
            value: FormValue::Selection(vec!["Blue".into(), "Red".into(), "Blue".into()]),
        },
    )
    .unwrap();
    let after = appearances(&d, f.id).unwrap();
    assert!(!after.is_empty());
    assert_ne!(
        before, after,
        "List appearance did not reflect the new selection"
    );
    let o = d.new_indirect(f.id.field, 0).unwrap();
    let indices = o.get_dict("I").unwrap().unwrap();
    assert_eq!(indices.len().unwrap(), 2);
    assert_eq!(indices.get_array(0).unwrap().unwrap().as_int().unwrap(), 0);
    assert_eq!(indices.get_array(1).unwrap().unwrap().as_int().unwrap(), 2);
    assert_eq!(
        page(&d, 0).unwrap()[0].value,
        FormValue::Selection(vec!["Red".into(), "Blue".into()])
    );
    export(&d, "list-selections.pdf");
}

#[test]
fn authoring_preserves_existing_inherited_default_appearance() {
    let mut d = blank();
    apply(
        &mut d,
        &FormEdit::Create(vec![spec(FieldKind::Text, "original", 40.)]),
    )
    .unwrap();
    let mut form = root(&d).unwrap().get_dict("AcroForm").unwrap().unwrap();
    put_text(&d, &mut form, "DA", "/PDFreeHelv 18 Tf 1 0 0 rg").unwrap();
    apply(
        &mut d,
        &FormEdit::Create(vec![spec(FieldKind::Text, "new", 100.)]),
    )
    .unwrap();
    assert_eq!(
        string(
            &root(&d).unwrap().get_dict("AcroForm").unwrap().unwrap(),
            "DA"
        )
        .unwrap(),
        "/PDFreeHelv 18 Tf 1 0 0 rg"
    );
}

#[test]
fn null_signature_values_are_unsigned_and_calculated_forms_reject_authoring() {
    let mut d = blank();
    apply(
        &mut d,
        &FormEdit::Create(vec![spec(FieldKind::DigitalSignature, "unsigned", 40.)]),
    )
    .unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    d.new_indirect(f.id.field, 0)
        .unwrap()
        .dict_put("V", d.new_null())
        .unwrap();
    assert!(!security(&d).unwrap().0);
    assert!(page(&d, 0).unwrap()[0].signable);
    let mut form = root(&d).unwrap().get_dict("AcroForm").unwrap().unwrap();
    form.dict_put("CO", d.new_array().unwrap()).unwrap();
    assert!(
        apply(
            &mut d,
            &FormEdit::Create(vec![spec(FieldKind::Text, "blocked", 90.)])
        )
        .is_err()
    );
}

#[test]
fn local_number_and_currency_metadata_round_trip_through_pdf() {
    let mut d = blank();
    let mut money = spec(FieldKind::Number, "total", 40.);
    money.number_format = "1.234,56".into();
    money.currency = "EUR".into();
    money.decimals = 2;
    apply(&mut d, &FormEdit::Create(vec![money.clone()])).unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    assert_eq!(f.spec.number_format, "1.234,56");
    assert_eq!(f.spec.currency, "EUR");
    let reopened = PdfDocument::from_bytes(&bytes(&d)).unwrap();
    let f = page(&reopened, 0).unwrap().remove(0);
    assert_eq!(f.spec.number_format, "1.234,56");
    assert_eq!(f.spec.currency, "EUR");
    assert_eq!(f.spec.decimals, 2);
}

#[test]
fn choice_properties_preserve_distinct_export_and_display_values() {
    let mut d = blank();
    let mut s = spec(FieldKind::Dropdown, "currency", 40.);
    s.options = vec!["US Dollar".into(), "Euro".into()];
    apply(&mut d, &FormEdit::Create(vec![s])).unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    let mut o = d.new_indirect(f.id.field, 0).unwrap();
    o.dict_put(
        "Opt",
        d.new_object_from_str("[[(USD)(US Dollar)] [(EUR)(Euro)]]")
            .unwrap(),
    )
    .unwrap();
    apply(
        &mut d,
        &FormEdit::SetValue {
            id: f.id,
            value: FormValue::Text("USD".into()),
        },
    )
    .unwrap();
    let mut spec = page(&d, 0).unwrap().remove(0).spec;
    spec.read_only = true;
    apply(&mut d, &FormEdit::Update { id: f.id, spec }).unwrap();
    let f = page(&d, 0).unwrap().remove(0);
    assert_eq!(f.value.text(), "USD");
    assert_eq!(f.export_values, vec!["USD", "EUR"]);
    assert!(
        appearances(&d, f.id)
            .unwrap()
            .iter()
            .any(|(_, content)| String::from_utf8_lossy(content).contains("US Dollar"))
    );
    assert_eq!(f.spec.options, vec!["US Dollar", "Euro"]);
    assert!(!f.editable);
    verify(&d, &PdfDocument::from_bytes(&bytes(&d)).unwrap()).unwrap();
    export(&d, "choice-export-values.pdf");
}
