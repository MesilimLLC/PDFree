//! Form-panel copy in the languages offered by the panel.
//!
//! Values and format names stay in the PDF's own metadata; this module only
//! changes what the panel shows and what assistive technology announces.
use crate::{AppWindow, FormText};
use slint::SharedString;
use viewer_core::{FieldKind, Locale};

/// Languages offered in the panel. More locale formats exist in viewer-core,
/// but only these two have a complete panel translation.
pub const UI_LOCALES: [Locale; 2] = [Locale::EnUs, Locale::EsEs];

pub fn locale_for_index(index: i32) -> Locale {
    UI_LOCALES
        .get(index.max(0) as usize)
        .copied()
        .unwrap_or(Locale::EnUs)
}

/// Tesseract model name for field detection in this panel language.
pub fn ocr_language(locale: Locale) -> &'static str {
    if locale == Locale::EsEs { "spa" } else { "eng" }
}

pub fn apply(ui: &AppWindow, locale: Locale) {
    ui.set_form_text(localize_shortcuts(text(locale)));
}

fn localize_shortcuts(mut copy: FormText) -> FormText {
    if cfg!(target_os = "macos") {
        copy.help = copy.help.replace("Ctrl+", "Cmd+").into();
        copy.issue_help = copy.issue_help.replace("Ctrl+", "Cmd+").into();
    }
    copy
}

/// Apply both the panel copy and the locale defaults for new fields.
pub fn apply_defaults(ui: &AppWindow, locale: Locale) {
    apply(ui, locale);
    ui.set_form_number_format(locale.number_format().into());
    ui.set_form_date(locale.date_format().into());
    ui.set_form_currency(text(locale).currency_none);
}

/// A saved field with no currency stores an empty string, but the panel shows
/// a translated "no currency" choice. Recognize either language's label.
pub fn is_currency_none(value: &str) -> bool {
    UI_LOCALES
        .iter()
        .any(|&locale| text(locale).currency_none.as_str() == value)
}

pub fn problem_label(locale: Locale, problem: viewer_core::FormProblem) -> &'static str {
    match (locale, problem) {
        (Locale::EsEs, viewer_core::FormProblem::MissingRequired) => "Campo obligatorio vacío",
        (Locale::EsEs, viewer_core::FormProblem::InvalidValue) => "Valor no válido",
        (_, viewer_core::FormProblem::MissingRequired) => "Required field is empty",
        (_, viewer_core::FormProblem::InvalidValue) => "Value is not valid",
    }
}

pub fn action_label(locale: Locale, action: Option<&str>) -> &'static str {
    let spanish = locale == Locale::EsEs;
    match action {
        Some("save" | "pending-save") => {
            if spanish {
                "Guardar"
            } else {
                "Save"
            }
        }
        Some("save-as") => {
            if spanish {
                "Guardar como"
            } else {
                "Save as"
            }
        }
        Some("print") => {
            if spanish {
                "Imprimir"
            } else {
                "Print"
            }
        }
        Some("rename") => {
            if spanish {
                "Cambiar nombre"
            } else {
                "Rename"
            }
        }
        Some("certificate-select") => {
            if spanish {
                "Firmar"
            } else {
                "Sign"
            }
        }
        _ => "",
    }
}

pub fn issue_summary(
    locale: Locale,
    missing: usize,
    invalid: usize,
    complete: bool,
    truncated: bool,
) -> String {
    let spanish = locale == Locale::EsEs;
    let mut parts: Vec<String> = Vec::new();
    if missing == 1 {
        parts.push(
            if spanish {
                "1 campo obligatorio está vacío"
            } else {
                "1 required field is empty"
            }
            .to_string(),
        );
    } else if missing > 1 {
        parts.push(if spanish {
            format!("{missing} campos obligatorios están vacíos")
        } else {
            format!("{missing} required fields are empty")
        });
    }
    if invalid == 1 {
        parts.push(
            if spanish {
                "1 valor no es válido"
            } else {
                "1 value is not valid"
            }
            .to_string(),
        );
    } else if invalid > 1 {
        parts.push(if spanish {
            format!("{invalid} valores no son válidos")
        } else {
            format!("{invalid} values are not valid")
        });
    }
    let joined = parts.join(if spanish { " y " } else { " and " });
    let mut text = if spanish {
        format!("{joined}. Seleccione un campo para ir a él.")
    } else {
        format!("{joined}. Select a field to go to it.")
    };
    if !complete {
        text.push_str(if spanish {
            " No se pudieron leer algunas páginas."
        } else {
            " Some pages could not be read."
        });
    }
    if truncated {
        text.push_str(if spanish {
            " No se muestran todos los problemas. Corrija estos y vuelva a comprobar."
        } else {
            " Some problems are not shown. Fix these, then check again."
        });
    }
    text
}

fn spanish_detection_scope(scope: &str) -> String {
    if scope == "whole document" {
        "todo el documento".to_string()
    } else if scope == "selected pages" {
        "páginas seleccionadas".to_string()
    } else if let Some(page) = scope.strip_prefix("page ") {
        format!("página {page}")
    } else if let Some(pages) = scope.strip_prefix("pages ") {
        format!("páginas {pages}")
    } else {
        scope.to_string()
    }
}

/// Spanish label for a signing-detail field; English is the key itself.
pub fn detail_label(locale: Locale, label: &str) -> String {
    if locale != Locale::EsEs {
        return label.to_string();
    }
    match label {
        "Signer" => "Firmante",
        "Reason" => "Motivo",
        "Location" => "Ubicación",
        "Contact" => "Contacto",
        "Signed (as the signer states)" => "Firmado (según declara el firmante)",
        "Issued to" => "Emitido a",
        "Issued by" => "Emitido por",
        "Serial number" => "Número de serie",
        "Valid from" => "Válido desde",
        "Valid until" => "Válido hasta",
        "SHA-256 fingerprint" => "Huella SHA-256",
        "Certificate" => "Certificado",
        other => other,
    }
    .into()
}

/// Spanish text for the signing and certificate-export messages built in code.
fn signing_status(message: &str) -> Option<String> {
    let label = |l: &str| match l {
        "Reason" => "El motivo",
        "Location" => "La ubicación",
        _ => "El contacto",
    };
    for l in ["Reason", "Location", "Contact"] {
        if message == format!("{l} must be at most 200 characters.") {
            return Some(format!(
                "{} debe tener como máximo 200 caracteres.",
                label(l)
            ));
        }
        if message == format!("{l} cannot contain control characters.") {
            return Some(format!(
                "{} no puede contener caracteres de control.",
                label(l)
            ));
        }
        if message == format!("{l} contains a reserved byte-range text.") {
            return Some(format!("{} contiene un texto reservado.", label(l)));
        }
    }
    if let Some(rest) = message.strip_prefix("Exported the signer's public certificate to ") {
        let path = rest.strip_suffix(". It contains no private key.")?;
        return Some(format!(
            "Se exportó el certificado público del firmante a {path}. No contiene clave privada."
        ));
    }
    message
        .strip_prefix("Could not export the certificate: ")
        .map(|e| format!("No se pudo exportar el certificado: {e}"))
}

/// Fill the `{n}` and `{limit}` placeholders of an over-limit template, so the
/// whole sentence comes from the locale instead of being pieced together
/// around the number.
pub fn interpolate_overage(template: &str, excess: i32, limit: i32) -> String {
    template
        .replace("{n}", &excess.to_string())
        .replace("{limit}", &limit.to_string())
}

/// Translate status and validation messages that the form worker or validator
/// produces. Unknown text passes through unchanged, so an error is never lost.
pub fn status(locale: Locale, message: &str) -> String {
    let scan_language = match message {
        "Offline English OCR is unavailable. Use the complete portable package, or place fields manually." => {
            Some(("English", "inglés"))
        }
        "Offline Spanish OCR is unavailable. Use the complete portable package, or place fields manually." => {
            Some(("Spanish", "español"))
        }
        _ => None,
    };
    if let Some((english, spanish)) = scan_language {
        return if locale == Locale::EsEs {
            format!(
                "La búsqueda de campos en {spanish} no está disponible. Use la versión portátil completa de PDFree o dibuje los campos a mano."
            )
        } else {
            format!(
                "PDFree can't look for fields in {english}. Use the full portable version of PDFree or draw the fields yourself."
            )
        };
    }
    if locale != Locale::EsEs {
        return message.to_string();
    }
    if let Some(text) = signing_status(message) {
        return text;
    }
    match message {
        "Fix the listed fields, then run the action again." => {
            "Corrija los campos indicados y vuelva a ejecutar la acción.".into()
        }
        "Checking every page for missing or invalid fields…" => {
            "Comprobando todas las páginas en busca de campos obligatorios o no válidos…".into()
        }
        "Checking after the field edit…" => "Comprobando después de editar el campo…".into(),
        "Some pages could not be read." => "No se pudieron leer algunas páginas.".into(),
        "The export destination cannot be the open PDF." => {
            "El destino de la exportación no puede ser el PDF abierto.".into()
        }
        "Could not verify the open PDF path." => {
            "No se pudo verificar la ruta del PDF abierto.".into()
        }
        "Could not verify the output destination." => {
            "No se pudo verificar el destino de salida.".into()
        }
        "This file was changed after it was signed, so the signature no longer covers all of it." => {
            "Este archivo se modificó después de firmarse, por lo que la firma ya no lo cubre por completo.".into()
        }
        "Choose a valid output filename." => {
            "Elija un nombre de archivo de salida válido.".into()
        }
        "The signature matched this file, but its certificate could not be read for display." => {
            "La firma coincide con este archivo, pero no se pudo leer su certificado para mostrarlo.".into()
        }
        "Choose a signing certificate first." => {
            "Elija primero un certificado de firma.".into()
        }
        "Choose where to save the signed PDF." => {
            "Elija dónde guardar el PDF firmado.".into()
        }
        _ if message.starts_with("Choose a .") && message.ends_with(" file for this export.") => {
            let extension = message
                .trim_start_matches("Choose a ")
                .trim_end_matches(" file for this export.");
            format!("Elija un archivo {extension} para esta exportación.")
        }
        "The check could not read every page. The action is on hold. Continue only if you are sure." => {
            "La comprobación no pudo leer todas las páginas. La acción está en espera. Continúe solo si está seguro.".into()
        }
        "No problems found on the pages that could be read." => {
            "No se encontraron problemas en las páginas que se pudieron leer.".into()
        }
        _ if message.starts_with("The form is complete. Checked ") => message
            .replacen(
                "The form is complete. Checked ",
                "El formulario está completo. Se comprobaron ",
                1,
            )
            .replace(" pages.", " páginas."),
        "Check cancelled. The action did not run." => {
            "Comprobación cancelada. La acción no se ejecutó.".into()
        }
        "The held action was cancelled. It did not run." => {
            "La acción pendiente se canceló. No se ejecutó.".into()
        }
        "Review this detected field: check its name and type, then confirm." => {
            "Revise este campo detectado: compruebe su nombre y tipo, y luego confirme.".into()
        }
        "No high-confidence fields need review." => {
            "Ningún campo de alta confianza necesita revisión.".into()
        }
        "No high-confidence fields on loaded pages need review." => {
            "Ningún campo de alta confianza en las páginas cargadas necesita revisión.".into()
        }
        "Select one or more fields to delete." => {
            "Seleccione uno o más campos para eliminar.".into()
        }
        "The selected fields are no longer available." => {
            "Los campos seleccionados ya no están disponibles.".into()
        }
        "Checking the form…" => "Comprobando el formulario…".into(),
        "Wait for the current file action to finish." => {
            "Espere a que termine la acción de archivo actual.".into()
        }
        "Wait for the field list to finish loading." => {
            "Espere a que termine de cargar la lista de campos.".into()
        }
        "Wait for the selected field to load." => {
            "Espere a que se cargue el campo seleccionado.".into()
        }
        _ if message.starts_with("You can delete up to ") => message
            .replacen("You can delete up to ", "Puede eliminar hasta ", 1)
            .replace(" fields at once.", " campos a la vez."),
        "Reading every field for the field list…" => {
            "Leyendo todos los campos para la lista de campos…".into()
        }
        "Matching the field list to this form…" => {
            "Comparando la lista de campos con este formulario…".into()
        }
        "Reading every field for the values file…" => {
            "Leyendo todos los campos para el archivo de valores…".into()
        }
        "Matching the file to this form…" => "Comparando el archivo con este formulario…".into(),
        "Preparing field detection…" => "Preparando la detección de campos…".into(),
        "Clearing saved field scan results…" => "Borrando los resultados guardados…".into(),
        _ if message.starts_with("Scanning ") && message.ends_with(" locally…") => {
            let scope = message
                .strip_prefix("Scanning ")
                .and_then(|message| message.strip_suffix(" locally…"))
                .unwrap_or_default();
            format!(
                "Reconociendo campos localmente… ({})",
                spanish_detection_scope(scope)
            )
        }
        _ if message.starts_with("Scanning ") && message.ends_with(" pages.") => {
            let progress = message
                .strip_prefix("Scanning ")
                .and_then(|message| message.strip_suffix(" pages."))
                .and_then(|message| message.rsplit_once(':'));
            if let Some((scope, count)) = progress {
                format!(
                    "Reconociendo campos localmente… ({}: {} páginas)",
                    spanish_detection_scope(scope),
                    count.trim()
                )
            } else {
                message.to_string()
            }
        }
        "Recognizing fields locally… Cancel before installation to leave the PDF unchanged." => {
            "Reconociendo campos localmente… Cancele antes de la instalación para no modificar el PDF.".into()
        }
        "This field cannot be copied." => "Este campo no se puede copiar.".into(),
        "This PDF does not permit new fields." => "Este PDF no permite campos nuevos.".into(),
        "Open a saved PDF to export its values." => {
            "Abra un PDF guardado para exportar sus valores.".into()
        }
        "PDFree could not read this field list. Choose a file saved with Save field list." => {
            "PDFree no pudo leer esta lista. Elija un archivo guardado con Guardar lista de campos.".into()
        }
        "Open a saved PDF to save its field list." => {
            "Abra un PDF guardado para guardar su lista de campos.".into()
        }
        "Enter 0–12 decimal places" => "Introduzca de 0 a 12 decimales".into(),
        "Enter a valid calendar date." => "Introduzca una fecha válida.".into(),
        _ if message.starts_with("Enter a date as ") => message
            .replacen("Enter a date as ", "Introduzca una fecha como ", 1)
            .replace(" (for example ", " (por ejemplo "),
        _ if message.starts_with("Enter a number with at most ") => message
            .replacen("Enter a number with at most ", "Introduzca un número con un máximo de ", 1)
            .replace(" decimal places; use ", " decimales; use ")
            .replace(" as the decimal separator.", " como separador decimal."),
        _ => message.to_string(),
    }
}

pub fn cache_cleared(locale: Locale, files: usize) -> String {
    if locale == Locale::EsEs {
        match files {
            0 => "No hay resultados guardados.".into(),
            1 => "Se borraron los resultados guardados: 1 archivo.".into(),
            _ => format!("Se borraron los resultados guardados: {files} archivos."),
        }
    } else {
        match files {
            0 => "There are no saved field scan results.".into(),
            1 => "Cleared saved field scan results: 1 file.".into(),
            _ => format!("Cleared saved field scan results: {files} files."),
        }
    }
}

pub fn cache_clear_failed(locale: Locale) -> String {
    if locale == Locale::EsEs {
        "No se pudieron borrar algunos resultados guardados. Cierre los programas que usan esos archivos e inténtelo de nuevo."
            .into()
    } else {
        "Some saved results could not be cleared. Close other apps using those files and try again."
            .into()
    }
}

/// Translated field-type name for panel status text. PDF metadata keeps the
/// stable English name from `FieldKind::label`.
pub fn kind_label(locale: Locale, kind: FieldKind) -> SharedString {
    kind_name(kind, &text(locale))
}

fn kind_name(kind: FieldKind, copy: &FormText) -> SharedString {
    match kind {
        FieldKind::Text => copy.kind_text.clone(),
        FieldKind::Multiline => copy.kind_multiline.clone(),
        FieldKind::Date => copy.kind_date.clone(),
        FieldKind::Number => copy.kind_number.clone(),
        FieldKind::Checkbox => copy.kind_checkbox.clone(),
        FieldKind::Radio => copy.kind_radio.clone(),
        FieldKind::Dropdown => copy.kind_dropdown.clone(),
        FieldKind::List => copy.kind_list.clone(),
        FieldKind::VisualSignature => copy.kind_visual_signature.clone(),
        FieldKind::DigitalSignature => copy.kind_digital_signature.clone(),
    }
}

/// One ordered list for the Type ComboBox: each kind in `FieldKind::ALL` order,
/// framed by All types and All signatures. Only kinds carry a count — a total
/// on an aggregate reads as a count of types, not of fields.
pub(crate) fn kind_filter_labels(
    copy: &FormText,
    counts: &[usize; FieldKind::ALL.len()],
) -> Vec<SharedString> {
    let mut labels = Vec::with_capacity(FieldKind::ALL.len() + 2);
    labels.push(copy.types_all.clone());
    labels.extend(
        FieldKind::ALL
            .iter()
            .enumerate()
            .map(|(index, kind)| format!("{} ({})", kind_name(*kind, copy), counts[index]).into()),
    );
    labels.push(copy.types_signatures.clone());
    labels
}

pub fn text(locale: Locale) -> FormText {
    if locale == Locale::EsEs {
        FormText {
            title: "Formulario".into(),
            close: "Cerrar el panel del formulario".into(),
            language: "Idioma".into(),
            help: "Haga clic en un campo de la página y escriba. En una lista, Tab y las flechas mueven entre opciones. En otros campos, Tab pasa al campo siguiente. F6 cambia entre la página y este panel. Ctrl+Mayús+C comprueba el formulario.".into(),
            help_short: "Haga clic en un campo y escriba.".into(),
            help_toggle: "Ayuda de teclado".into(),
            check_form: "Comprobar formulario".into(),
            check_form_name: "Compruebe si faltan respuestas o hay errores".into(),
            cancel: "Cancelar".into(),
            cancel_name: "Cancelar la acción pendiente".into(),
            issue_help: "Ctrl+Arriba/Abajo salta al problema siguiente o anterior.".into(),
            continue_to: "Continuar con ".into(),
            previous: "Anterior".into(),
            next: "Siguiente".into(),
            previous_problem: "Problema anterior".into(),
            next_problem: "Problema siguiente".into(),
            no_field_selected: "Ningún campo seleccionado".into(),
            first_field: "Ir al primer campo".into(),
            add_field: "Añadir un campo".into(),
            text_type: "Texto".into(),
            choice_type: "Opción".into(),
            signature_type: "Firma".into(),
            draw: "Dibujar un campo".into(),
            drawing: "Arrastre en la página para dibujar un campo".into(),
            field_properties: "Propiedades del campo".into(),
            label: "Etiqueta".into(),
            section: "Sección: ".into(),
            field_name: "Nombre del campo: ".into(),
            required: "Obligatorio".into(),
            read_only: "Solo lectura".into(),
            date_format: "Formato de fecha".into(),
            number_format: "Formato de número".into(),
            currency: "Moneda (vacío para ninguna)".into(),
            currency_none: "Sin moneda".into(),
            decimals: "Decimales (0–12)".into(),
            local_format: "Formato local: ".into(),
            radio_group: "Nombre del grupo de opciones".into(),
            choice_options: "Opciones, una por línea".into(),
            apply_properties: "Aplicar propiedades".into(),
            duplicate: "Duplicar".into(),
            delete: "Eliminar".into(),
            delete_this_field: "Eliminar este campo".into(),
            delete_selected: "Eliminar seleccionados".into(),
            select_for_delete: "Seleccionar para eliminar".into(),
            clear_selection: "Borrar selección".into(),
            show_all_fields: "Mostrar todos los campos".into(),
            select_all_shown: "Seleccionar campos eliminables".into(),
            apply_confirm: "Aplicar y confirmar".into(),
            repeat: "Copiar diseño a filas repetidas".into(),
            detect_fields: "Detectar campos".into(),
            scope_current: "Página actual".into(),
            scope_selected: "Páginas seleccionadas".into(),
            scope_whole: "Documento completo".into(),
            pages: "Páginas, por ejemplo 1-3".into(),
            detect: "Detectar campos".into(),
            review_uncertain: "Revisar campos sugeridos".into(),
            review_suggested: "Tipo sugerido: ".into(),
            use_suggested: "Usar ".into(),
            review_suggestion_note: "Define el tipo y confirma este campo.".into(),
            review_signature_requires_empty: "Borre el texto guardado y el borrador antes de convertirlo.".into(),
            confirm_high: "Confirmar coincidencias probables".into(),
            confirm_high_loaded: "Confirmar coincidencias probables en páginas cargadas".into(),
            cancel_detection: "Dejar de buscar campos".into(),
            clear_cache: "Borrar resultados guardados".into(),
            values_file: "Respuestas del formulario".into(),
            values_help: "Guarde o cargue las respuestas en un archivo CSV. Deje la columna Name como está para que cada respuesta vaya al campo correcto.".into(),
            export_values: "Guardar respuestas".into(),
            import_values: "Cargar respuestas".into(),
            field_list: "Lista de campos".into(),
            field_list_help: "Guarde la posición de los campos para usarla en otra copia del mismo formulario.".into(),
            save_field_list: "Guardar lista de campos".into(),
            apply_field_list: "Aplicar lista de campos".into(),
            selected_field: "Campo seleccionado".into(),
            selected: "Seleccionado".into(),
            sign_type: "Escribir firma visual".into(),
            sign_draw: "Dibujar firma visual".into(),
            sign_import: "Importar imagen de firma".into(),
            sign_add: "Agregar firma visual…".into(),
            sign_clear: "Borrar firma visual".into(),
            sign_certificate: "Firmar con certificado…".into(),
            sign_visual_explain: "Agregue una firma visible en la página. Use un campo de firma digital para firmar con un certificado.".into(),
            sign_visual_kind_help: "Marca visible en la página (escribir, dibujar o imagen). No verifica identidad.".into(),
            sign_digital_kind_help: "Firma criptográfica con certificado (.pfx/.p12) que protege y verifica el PDF.".into(),
            sign_save_now: "Guardar ahora".into(),
            sign_tab_type: "Escribir".into(),
            sign_tab_draw: "Dibujar".into(),
            sign_tab_import: "Importar imagen…".into(),
            sign_text_label: "Texto de firma".into(),
            sign_text_hint: "Escriba su nombre".into(),
            sign_font_label: "Fuente de firma".into(),
            sign_draw_hint: "Dibuje su firma aquí".into(),
            sign_place: "Colocar firma".into(),
            sign_clear_short: "Borrar".into(),
            sign_cert_label: "Certificado".into(),
            sign_choose: "Elegir…".into(),
            sign_not_chosen: "Sin elegir".into(),
            sign_signing: "Firmando…".into(),
            sign_save_first: "Guarde los cambios antes de firmar con un certificado.".into(),
            sign_undo_stroke: "Deshacer trazo".into(),
            sign_redo_stroke: "Rehacer trazo".into(),
            sign_undo_short: "Deshacer".into(),
            sign_redo_short: "Rehacer".into(),
            cancel_signing: "Cancelar firma".into(),
            review_one: "1 campo detectado necesita revisión".into(),
            review_many: " campos detectados necesitan revisión".into(),
            review_partial: "No se pudieron comprobar algunas páginas para la revisión".into(),
            review_partial_one: "Al menos 1 campo detectado necesita revisión".into(),
            review_partial_many: "Al menos ".into(),
            field_prefix: "Campo del formulario: ".into(),
            review_suffix: "necesita revisión".into(),
            review_badge: "Revisar".into(),
            review_queue: "Campos por revisar".into(),
            value_for: "Valor de ".into(),
            password_for: "Contraseña de ".into(),
            move_field: "Mover campo ".into(),
            resize_field: "Cambiar tamaño del campo ".into(),
            kind_text: "Texto".into(),
            kind_multiline: "Texto multilínea".into(),
            kind_date: "Fecha".into(),
            kind_number: "Número".into(),
            kind_checkbox: "Casilla".into(),
            kind_radio: "Botón de opción".into(),
            kind_dropdown: "Lista desplegable".into(),
            kind_list: "Lista".into(),
            kind_visual_signature: "Firma visual".into(),
            kind_digital_signature: "Firma digital".into(),
            sign_explain: "Use su certificado para firmar una copia del PDF guardado. La copia firmada se abre solo para lectura.".into(),
            sign_password: "Contraseña del certificado".into(),
            sign_password_hint: "Contraseña del archivo de certificado".into(),
            sign_target_prefix: "Guardar copia firmada en: ".into(),
            sign_reason: "Motivo (opcional)".into(),
            sign_reason_hint: "Por qué firma".into(),
            sign_location: "Ubicación (opcional)".into(),
            sign_location_hint: "Dónde firma".into(),
            sign_contact: "Contacto (opcional)".into(),
            sign_contact_hint: "Correo o teléfono para consultas".into(),
            sign_note: "PDFree comprueba que la firma coincida con el archivo. No comprueba si el certificado es de confianza o si quien lo emitió lo ha retirado. Usted indica el motivo, la ubicación y los datos de contacto.".into(),
            sign_apply: "Firmar PDF".into(),
            count_reason: "Motivo".into(),
            count_location: "Ubicación".into(),
            count_contact: "Contacto".into(),
            limit_over_reason: "El motivo supera el límite de {limit} caracteres en {n}.".into(),
            limit_over_location: "La ubicación supera el límite de {limit} caracteres en {n}.".into(),
            limit_over_contact: "El contacto supera el límite de {limit} caracteres en {n}.".into(),
            details_open: "Detalles de la firma…".into(),
            details_title: "Detalles de la firma".into(),
            details_note: "PDFree confirmó que la firma coincide con este archivo. No comprobó si el certificado es de confianza o si quien lo emitió lo ha retirado. El firmante indicó el motivo, la ubicación, los datos de contacto y la hora.".into(),
            details_export: "Exportar certificado…".into(),
            details_copy: "Copiar detalles".into(),
            details_copied: "Detalles de la firma copiados.".into(),
            details_close: "Cerrar".into(),
            page_prefix: "Página ".into(),
            loading_field: "Cargando el campo seleccionado…".into(),
            field_fallback: "Campo sin etiqueta".into(),
            fields: "Campos".into(),
            field_search: "Buscar campos".into(),
            field_search_placeholder: "Buscar etiqueta, nombre o sección".into(),
            field_filter: "Mostrar".into(),
            field_type: "Tipo".into(),
            types_all: "Todos los tipos".into(),
            types_signatures: "Todas las firmas".into(),
            filter_all: "Todos los campos".into(),
            filter_empty: "Vacíos".into(),
            filter_review: "Necesitan revisión".into(),
            filter_required: "Obligatorios".into(),
            group_by: "Agrupar por".into(),
            group_page: "Página".into(),
            group_section: "Sección".into(),
            no_section: "Sin sección".into(),
            fields_empty: "Ningún campo coincide.".into(),
            fields_none: "Este formulario no tiene campos.".into(),
            fields_loading: "Cargando campos…".into(),
            field_blank: "Vacío".into(),
            field_hidden: "Oculto".into(),
            field_word_one: "campo".into(),
            field_word_many: "campos".into(),
            fields_zoom_hint: "Seleccione un campo para acercarlo.".into(),
            field_review: "Necesita revisión".into(),
        }
    } else {
        FormText {
            title: "Form".into(),
            close: "Close form panel".into(),
            language: "Language".into(),
            help: "Click a field on the page and type. In a list, Tab and the arrow keys move between choices. Elsewhere, Tab moves to the next field. F6 moves between the page and this panel. Ctrl+Shift+C checks the form.".into(),
            help_short: "Click a field on the page and type.".into(),
            help_toggle: "Keyboard help".into(),
            check_form: "Check form".into(),
            check_form_name: "Check for missing answers or errors".into(),
            cancel: "Cancel".into(),
            cancel_name: "Cancel the pending action".into(),
            issue_help: "Ctrl+Up/Down jumps to the next or previous problem.".into(),
            continue_to: "Continue to ".into(),
            previous: "Previous".into(),
            next: "Next".into(),
            previous_problem: "Previous problem".into(),
            next_problem: "Next problem".into(),
            no_field_selected: "No field selected".into(),
            first_field: "Go to first field".into(),
            add_field: "Add a field".into(),
            text_type: "Text".into(),
            choice_type: "Choice".into(),
            signature_type: "Signature".into(),
            draw: "Draw a field".into(),
            drawing: "Drag on the page to draw a field".into(),
            field_properties: "Field properties".into(),
            label: "Label".into(),
            section: "Section: ".into(),
            field_name: "Field name: ".into(),
            required: "Required".into(),
            read_only: "Read only".into(),
            date_format: "Date format".into(),
            number_format: "Number format".into(),
            currency: "Currency (blank for none)".into(),
            currency_none: "No currency".into(),
            decimals: "Decimal places (0–12)".into(),
            local_format: "Local format: ".into(),
            radio_group: "Radio group name".into(),
            choice_options: "Choices, one per line".into(),
            apply_properties: "Apply properties".into(),
            duplicate: "Duplicate".into(),
            delete: "Delete".into(),
            delete_this_field: "Delete this field".into(),
            delete_selected: "Delete selected".into(),
            select_for_delete: "Select for deletion".into(),
            clear_selection: "Clear selection".into(),
            show_all_fields: "Show all fields".into(),
            select_all_shown: "Select deletable shown".into(),
            apply_confirm: "Apply and confirm".into(),
            repeat: "Copy layout to repeated rows".into(),
            detect_fields: "Detect fields".into(),
            scope_current: "Current page".into(),
            scope_selected: "Selected pages".into(),
            scope_whole: "Whole document".into(),
            pages: "Pages, e.g. 1-3".into(),
            detect: "Detect fields".into(),
            review_uncertain: "Review suggested fields".into(),
            review_suggested: "Suggested type: ".into(),
            use_suggested: "Use ".into(),
            review_suggestion_note: "Sets the type and confirms this field.".into(),
            review_signature_requires_empty: "Clear the saved text and draft before converting it.".into(),
            confirm_high: "Confirm likely matches".into(),
            confirm_high_loaded: "Confirm likely matches on loaded pages".into(),
            cancel_detection: "Stop looking for fields".into(),
            clear_cache: "Clear saved scan results".into(),
            values_file: "Form answers".into(),
            values_help: "Save or load answers as a CSV file. Leave the Name column unchanged so answers go into the right fields.".into(),
            export_values: "Save answers".into(),
            import_values: "Load answers".into(),
            field_list: "Field list".into(),
            field_list_help: "Save where the fields are and reuse that layout on another copy of this form.".into(),
            save_field_list: "Save field list".into(),
            apply_field_list: "Apply field list".into(),
            selected_field: "Selected field".into(),
            selected: "Selected".into(),
            sign_type: "Type visual signature".into(),
            sign_draw: "Draw visual signature".into(),
            sign_import: "Import signature image".into(),
            sign_add: "Add visual signature…".into(),
            sign_clear: "Clear visual signature".into(),
            sign_certificate: "Sign with certificate…".into(),
            sign_visual_explain: "Add a signature people can see on the page. Use a digital signature field to sign with a certificate.".into(),
            sign_visual_kind_help: "Visible mark on the page (type, draw, or image). Does not verify identity.".into(),
            sign_digital_kind_help: "Cryptographic certificate signature (.pfx/.p12) that locks and verifies the PDF.".into(),
            sign_save_now: "Save now".into(),
            sign_tab_type: "Type".into(),
            sign_tab_draw: "Draw".into(),
            sign_tab_import: "Import image…".into(),
            sign_text_label: "Signature text".into(),
            sign_text_hint: "Type your name".into(),
            sign_font_label: "Signature font".into(),
            sign_draw_hint: "Draw your signature here".into(),
            sign_place: "Place signature".into(),
            sign_clear_short: "Clear".into(),
            sign_cert_label: "Certificate".into(),
            sign_choose: "Choose…".into(),
            sign_not_chosen: "Not chosen".into(),
            sign_signing: "Signing…".into(),
            sign_save_first: "Save changes before signing with a certificate.".into(),
            sign_undo_stroke: "Undo last stroke".into(),
            sign_redo_stroke: "Redo stroke".into(),
            sign_undo_short: "Undo".into(),
            sign_redo_short: "Redo".into(),
            cancel_signing: "Cancel signing".into(),
            review_one: "1 detected field needs review".into(),
            review_many: " detected fields need review".into(),
            review_partial: "Some pages could not be checked for review".into(),
            review_partial_one: "At least 1 detected field needs review".into(),
            review_partial_many: "At least ".into(),
            field_prefix: "Form field: ".into(),
            review_suffix: "needs review".into(),
            review_badge: "Review".into(),
            review_queue: "Fields to review".into(),
            value_for: "Value for ".into(),
            password_for: "Password for ".into(),
            move_field: "Move field ".into(),
            resize_field: "Resize field ".into(),
            kind_text: "Text".into(),
            kind_multiline: "Multi-line text".into(),
            kind_date: "Date".into(),
            kind_number: "Number".into(),
            kind_checkbox: "Checkbox".into(),
            kind_radio: "Radio button".into(),
            kind_dropdown: "Dropdown".into(),
            kind_list: "List".into(),
            kind_visual_signature: "Visual signature".into(),
            kind_digital_signature: "Digital signature".into(),
            sign_explain: "Use your certificate to sign a copy of the saved PDF. The signed copy opens for viewing only.".into(),
            sign_password: "Certificate password".into(),
            sign_password_hint: "Password for the certificate file".into(),
            sign_target_prefix: "Save signed copy to: ".into(),
            sign_reason: "Reason (optional)".into(),
            sign_reason_hint: "Why you are signing".into(),
            sign_location: "Location (optional)".into(),
            sign_location_hint: "Where you are signing".into(),
            sign_contact: "Contact (optional)".into(),
            sign_contact_hint: "Email or phone for questions".into(),
            sign_note: "PDFree checks that the signature matches the file. It does not check whether the certificate is trusted or the issuer has withdrawn it. You provide the reason, location, and contact details.".into(),
            sign_apply: "Sign PDF".into(),
            count_reason: "Reason".into(),
            count_location: "Location".into(),
            count_contact: "Contact".into(),
            limit_over_reason: "Reason exceeds the {limit}-character limit by {n}.".into(),
            limit_over_location: "Location exceeds the {limit}-character limit by {n}.".into(),
            limit_over_contact: "Contact exceeds the {limit}-character limit by {n}.".into(),
            details_open: "Signature details…".into(),
            details_title: "Signature details".into(),
            details_note: "PDFree confirmed the signature matches this file. It did not check whether the certificate is trusted or the issuer has withdrawn it. The signer provided the reason, location, contact details, and time.".into(),
            details_export: "Export certificate…".into(),
            details_copy: "Copy details".into(),
            details_copied: "Copied signature details.".into(),
            details_close: "Close".into(),
            page_prefix: "Page ".into(),
            loading_field: "Loading the selected field…".into(),
            field_fallback: "Unlabelled field".into(),
            fields: "Fields".into(),
            field_search: "Search fields".into(),
            field_search_placeholder: "Search label, name, or section".into(),
            field_filter: "Show".into(),
            field_type: "Type".into(),
            types_all: "All types".into(),
            types_signatures: "All signatures".into(),
            filter_all: "All fields".into(),
            filter_empty: "Empty".into(),
            filter_review: "Needs review".into(),
            filter_required: "Required".into(),
            group_by: "Group by".into(),
            group_page: "Page".into(),
            group_section: "Section".into(),
            no_section: "No section".into(),
            fields_empty: "No fields match.".into(),
            fields_none: "No fields in this form.".into(),
            fields_loading: "Loading fields…".into(),
            field_blank: "Blank".into(),
            field_hidden: "Hidden".into(),
            field_word_one: "field".into(),
            field_word_many: "fields".into(),
            fields_zoom_hint: "Select a field to zoom to it.".into(),
            field_review: "Needs review".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_copy_is_the_default_source() {
        let english = text(Locale::EnUs);
        assert_eq!(english.title, "Form");
        assert_eq!(english.required, "Required");
        assert_eq!(english.field_prefix, "Form field: ");
    }

    #[test]
    fn type_filter_labels_follow_every_field_kind() {
        for locale in UI_LOCALES {
            let copy = text(locale);
            let counts: [usize; FieldKind::ALL.len()] = std::array::from_fn(|index| index + 1);
            let labels = kind_filter_labels(&copy, &counts);
            assert_eq!(labels.len(), FieldKind::ALL.len() + 2);
            assert_eq!(labels[0].as_str(), copy.types_all.as_str());
            for (i, kind) in FieldKind::ALL.iter().enumerate() {
                assert_eq!(
                    labels[i + 1].as_str(),
                    format!("{} ({})", kind_name(*kind, &copy), i + 1)
                );
            }
            assert_eq!(
                labels.last().unwrap().as_str(),
                copy.types_signatures.as_str()
            );
        }
    }

    #[test]
    fn export_destination_errors_are_translated() {
        for (english, spanish) in [
            (
                "Choose a .cer file for this export.",
                "Elija un archivo .cer para esta exportación.",
            ),
            (
                "Choose a .json file for this export.",
                "Elija un archivo .json para esta exportación.",
            ),
            (
                "The export destination cannot be the open PDF.",
                "El destino de la exportación no puede ser el PDF abierto.",
            ),
            (
                "Could not verify the open PDF path.",
                "No se pudo verificar la ruta del PDF abierto.",
            ),
            (
                "Could not verify the output destination.",
                "No se pudo verificar el destino de salida.",
            ),
            (
                "This file was changed after it was signed, so the signature no longer covers all of it.",
                "Este archivo se modificó después de firmarse, por lo que la firma ya no lo cubre por completo.",
            ),
            (
                "Choose a valid output filename.",
                "Elija un nombre de archivo de salida válido.",
            ),
        ] {
            assert_eq!(status(Locale::EsEs, english), spanish);
            assert_eq!(status(Locale::EnUs, english), english);
        }
    }

    #[test]
    fn over_limit_note_reads_correctly_for_one_character() {
        for (locale, expected_reason, expected_location) in [
            (
                Locale::EnUs,
                "Reason exceeds the 200-character limit by 1.",
                "Location exceeds the 200-character limit by 1.",
            ),
            (
                Locale::EsEs,
                "El motivo supera el límite de 200 caracteres en 1.",
                "La ubicación supera el límite de 200 caracteres en 1.",
            ),
        ] {
            let copy = text(locale);
            assert_eq!(
                interpolate_overage(copy.limit_over_reason.as_str(), 1, 200),
                expected_reason
            );
            assert_eq!(
                interpolate_overage(copy.limit_over_location.as_str(), 1, 200),
                expected_location
            );
        }
    }

    #[test]
    fn signing_copy_is_translated() {
        let spanish = text(Locale::EsEs);
        assert_eq!(spanish.sign_apply, "Firmar PDF");
        assert_eq!(spanish.details_title, "Detalles de la firma");
        assert!(spanish.details_note.starts_with("PDFree confirmó"));
        assert!(
            text(Locale::EnUs)
                .details_note
                .starts_with("PDFree confirmed")
        );
        assert_eq!(text(Locale::EnUs).sign_apply, "Sign PDF");
        assert_eq!(detail_label(Locale::EsEs, "Issued by"), "Emitido por");
        assert_eq!(detail_label(Locale::EnUs, "Issued by"), "Issued by");
        assert_eq!(
            status(Locale::EsEs, "Reason must be at most 200 characters."),
            "El motivo debe tener como máximo 200 caracteres."
        );
        assert_eq!(
            status(
                Locale::EsEs,
                "The signature matched this file, but its certificate could not be read for display."
            ),
            "La firma coincide con este archivo, pero no se pudo leer su certificado para mostrarlo."
        );
        assert_eq!(
            status(Locale::EsEs, "Could not export the certificate: denied"),
            "No se pudo exportar el certificado: denied"
        );
        assert_eq!(
            status(Locale::EnUs, "Reason must be at most 200 characters."),
            "Reason must be at most 200 characters."
        );
    }

    #[test]
    fn spanish_copy_does_not_fall_back_to_english() {
        let spanish = text(Locale::EsEs);
        assert_eq!(spanish.title, "Formulario");
        assert_eq!(spanish.required, "Obligatorio");
        assert_eq!(spanish.fields, "Campos");
        assert_eq!(spanish.filter_empty, "Vacíos");
        assert_eq!(spanish.filter_review, "Necesitan revisión");
        assert_eq!(spanish.field_type, "Tipo");
        assert_eq!(spanish.types_all, "Todos los tipos");
        assert_eq!(spanish.types_signatures, "Todas las firmas");
        assert_eq!(spanish.kind_visual_signature, "Firma visual");
        assert_eq!(spanish.field_blank, "Vacío");
        assert_eq!(spanish.field_hidden, "Oculto");
        assert_eq!(spanish.select_for_delete, "Seleccionar para eliminar");
        assert_eq!(spanish.group_section, "Sección");
        assert_eq!(spanish.review_badge, "Revisar");
        assert_eq!(spanish.review_suggested, "Tipo sugerido: ");
        assert_eq!(spanish.confirm_high, "Confirmar coincidencias probables");
        assert_eq!(spanish.loading_field, "Cargando el campo seleccionado…");
        assert!(is_currency_none(&spanish.currency_none));
        assert!(!is_currency_none("USD"));
        assert_eq!(locale_for_index(1), Locale::EsEs);
        assert_eq!(locale_for_index(99), Locale::EnUs);
        assert_eq!(ocr_language(Locale::EnUs), "eng");
        assert_eq!(ocr_language(Locale::EsEs), "spa");
    }

    #[test]
    fn spanish_status_actions_and_issue_summary_translate() {
        assert_eq!(action_label(Locale::EsEs, Some("save")), "Guardar");
        assert_eq!(
            status(
                Locale::EsEs,
                "Fix the listed fields, then run the action again."
            ),
            "Corrija los campos indicados y vuelva a ejecutar la acción."
        );
        let summary = issue_summary(Locale::EsEs, 2, 1, true, false);
        assert!(summary.contains("2 campos obligatorios están vacíos y 1 valor no es válido"));
        assert_eq!(
            status(Locale::EsEs, "Wait for the current file action to finish."),
            "Espere a que termine la acción de archivo actual."
        );
        assert_eq!(
            status(Locale::EsEs, "Wait for the field list to finish loading."),
            "Espere a que termine de cargar la lista de campos."
        );
        assert_eq!(
            status(Locale::EsEs, "Wait for the selected field to load."),
            "Espere a que se cargue el campo seleccionado."
        );
        assert_eq!(
            status(Locale::EsEs, "You can delete up to 2000 fields at once."),
            "Puede eliminar hasta 2000 campos a la vez."
        );
        assert_eq!(
            status(
                Locale::EsEs,
                "Recognizing fields locally… Cancel before installation to leave the PDF unchanged."
            ),
            "Reconociendo campos localmente… Cancele antes de la instalación para no modificar el PDF."
        );
        assert!(
            status(
                Locale::EsEs,
                "Offline Spanish OCR is unavailable. Use the complete portable package, or place fields manually."
            )
            .starts_with("La búsqueda de campos en español no está disponible")
        );
        assert_eq!(
            problem_label(Locale::EsEs, viewer_core::FormProblem::MissingRequired),
            "Campo obligatorio vacío"
        );
    }
}
