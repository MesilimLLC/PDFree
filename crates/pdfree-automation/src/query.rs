use crate::mutation::validate_new_output;
use crate::{
    AnnotationResult, AnnotationsPageResult, AnnotationsResult, AutoError, AutomationSession,
    DetectionConfidenceResult, FormFieldResult, FormsResult, LinkDestinationWire, LinksPageResult,
    LinksResult, OutlineEntryResult, OutlinesResult, PageLinkResult, PageTextResult, RenderResult,
    SearchHitResult, SearchResult, external_page, external_pages, file_size,
};
use pdf_engine::Event;
use pdfree_protocol::FormValueWire;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use viewer_core::{Annotation, FormValue, LinkDestination};

fn page_text_to_string(text: &viewer_core::PageText) -> String {
    let mut output = String::new();
    let mut line = None;
    for glyph in &text.glyphs {
        if line != Some(glyph.line) {
            if line.is_some() {
                output.push('\n');
            }
            line = Some(glyph.line);
        }
        output.push(glyph.ch);
    }
    output
}

fn link_destination(destination: &LinkDestination) -> LinkDestinationWire {
    match destination {
        LinkDestination::Internal { page, x, y } => LinkDestinationWire::Internal {
            page: *page as u32 + 1,
            x: *x,
            y: *y,
        },
        LinkDestination::External(uri) => LinkDestinationWire::External { uri: uri.clone() },
        LinkDestination::Unsupported(action) => LinkDestinationWire::Unsupported {
            action: action.clone(),
        },
    }
}

fn form_value_wire(value: &FormValue, password: bool) -> FormValueWire {
    if password {
        return match value {
            FormValue::Text(_) => FormValueWire::Text {
                text: String::new(),
            },
            FormValue::Selection(_) => FormValueWire::Selection { values: vec![] },
        };
    }
    FormValueWire::from(value)
}

fn page_selection_or_all(
    state: &crate::SessionState,
    pages: Option<&[usize]>,
) -> Result<Vec<usize>, AutoError> {
    match pages {
        Some(pages) => external_pages(state, pages),
        None => Ok((0..state.info.pages).collect()),
    }
}

impl AutomationSession {
    pub fn text(&self, pages: &[usize]) -> Result<Vec<PageTextResult>, AutoError> {
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        if !state.info.can_copy {
            return Err(AutoError::permission_denied(
                "This PDF does not permit text extraction",
            ));
        }
        let internal = external_pages(&state, pages)?;
        let revision = state.revision;
        let document = self.inner.document;
        drop(state);
        let mut output = Vec::with_capacity(internal.len());
        for chunk in internal.chunks(16) {
            self.inner.engine().text_pages(document, chunk.to_vec());
            let mut pending: HashSet<usize> = chunk.iter().copied().collect();
            let mut received = HashMap::new();
            let deadline = self.deadline()?;
            while !pending.is_empty() {
                match self.recv_event(deadline)? {
                    Event::Text {
                        document: id,
                        page,
                        text,
                    } if id == document && pending.remove(&page) => {
                        received.insert(page, text);
                    }
                    Event::ReaderError {
                        document: id,
                        operation: "text",
                        page: Some(page),
                        message,
                    } if id == document && pending.remove(&page) => {
                        return Err(AutoError::engine_message(message));
                    }
                    _ => {}
                }
            }
            for page in chunk {
                let text = received.remove(page).ok_or_else(|| {
                    AutoError::engine("PDF engine completed without a page text result")
                })?;
                output.push(PageTextResult {
                    revision,
                    page: *page as u32 + 1,
                    glyph_count: text.glyphs.len(),
                    truncated: text.truncated,
                    text: page_text_to_string(&text),
                });
            }
        }
        Ok(output)
    }

    pub fn search(&self, query: &str, max_hits: usize) -> Result<SearchResult, AutoError> {
        if query.is_empty() || query.len() > 512 || query.contains('\0') {
            return Err(AutoError::invalid_input(
                "search query must contain 1-512 characters without NUL",
            ));
        }
        if max_hits == 0 || max_hits > 10_000 {
            return Err(AutoError::invalid_input(
                "max_hits must be in the range 1..=10000",
            ));
        }
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        if !state.info.can_copy {
            return Err(AutoError::permission_denied(
                "This PDF does not permit text search",
            ));
        }
        let revision = state.revision;
        let total_pages = state.info.pages;
        drop(state);
        let document = self.inner.document;
        let search = self.next_search();
        self.inner.engine().search(document, search, query);
        let mut hits = Vec::new();
        let mut truncated = false;
        let deadline = self.deadline()?;
        let (scanned_pages, errors) = loop {
            match self.recv_event(deadline)? {
                Event::SearchPage {
                    document: id,
                    search: id_search,
                    hits: page_hits,
                    scanned,
                    done,
                    truncated: engine_truncated,
                    errors: event_errors,
                    ..
                } if id == document && id_search == search => {
                    truncated |= engine_truncated;
                    for hit in page_hits {
                        if hits.len() < max_hits {
                            hits.push(SearchHitResult {
                                page: hit.page as u32 + 1,
                                rects: hit.rects.into_iter().map(Into::into).collect(),
                            });
                        } else {
                            truncated = true;
                        }
                    }
                    if done {
                        break (scanned, event_errors);
                    }
                    if hits.len() >= max_hits {
                        truncated = true;
                        let replacement = self.next_search();
                        self.inner.engine().search(document, replacement, "");
                        break (scanned, event_errors);
                    }
                }
                _ => {}
            }
        };
        let hit_count = hits.len();
        Ok(SearchResult {
            revision,
            query: query.to_owned(),
            hits,
            hit_count,
            scanned_pages: scanned_pages as u32,
            total_pages: total_pages as u32,
            truncated,
            errors,
        })
    }

    pub fn outlines(&self) -> Result<OutlinesResult, AutoError> {
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        let revision = state.revision;
        let document = self.inner.document;
        drop(state);
        self.inner.engine().outlines(document, revision);
        let deadline = self.deadline()?;
        loop {
            match self.recv_event(deadline)? {
                Event::Outlines {
                    document: id,
                    revision: event_revision,
                    entries,
                    truncated,
                } if id == document && event_revision == revision => {
                    return Ok(OutlinesResult {
                        revision,
                        entries: entries
                            .iter()
                            .map(|entry| OutlineEntryResult {
                                title: entry.title.clone(),
                                depth: entry.depth,
                                destination: link_destination(&entry.destination),
                            })
                            .collect(),
                        truncated,
                    });
                }
                Event::ReaderError {
                    document: id,
                    operation: "outlines",
                    message,
                    ..
                } if id == document => return Err(AutoError::engine_message(message)),
                _ => {}
            }
        }
    }

    pub fn links(&self, pages: Option<&[usize]>) -> Result<LinksResult, AutoError> {
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        let internal = page_selection_or_all(&state, pages)?;
        let revision = state.revision;
        let document = self.inner.document;
        drop(state);
        let mut output = Vec::new();
        for chunk in internal.chunks(16) {
            self.inner
                .engine()
                .links_pages(document, revision, chunk.to_vec());
            let mut pending: HashSet<usize> = chunk.iter().copied().collect();
            let mut received = HashMap::new();
            let deadline = self.deadline()?;
            while !pending.is_empty() {
                match self.recv_event(deadline)? {
                    Event::Links {
                        document: id,
                        revision: event_revision,
                        page,
                        links,
                        truncated,
                    } if id == document && event_revision == revision && pending.remove(&page) => {
                        received.insert(
                            page,
                            LinksPageResult {
                                page: page as u32 + 1,
                                links: links
                                    .iter()
                                    .map(|link| PageLinkResult {
                                        bounds: link.bounds.into(),
                                        destination: link_destination(&link.destination),
                                    })
                                    .collect(),
                                truncated,
                                error: None,
                            },
                        );
                    }
                    Event::ReaderError {
                        document: id,
                        operation: "links",
                        page: Some(page),
                        message,
                    } if id == document && pending.remove(&page) => {
                        received.insert(
                            page,
                            LinksPageResult {
                                page: page as u32 + 1,
                                links: vec![],
                                truncated: false,
                                error: Some(message),
                            },
                        );
                    }
                    _ => {}
                }
            }
            for page in chunk {
                output.push(received.remove(page).ok_or_else(|| {
                    AutoError::engine("PDF engine completed without a links result")
                })?);
            }
        }
        Ok(LinksResult {
            revision,
            pages: output,
        })
    }

    pub fn annotations(&self, pages: Option<&[usize]>) -> Result<AnnotationsResult, AutoError> {
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        let internal = page_selection_or_all(&state, pages)?;
        let revision = state.revision;
        let document = self.inner.document;
        drop(state);
        let mut output = Vec::new();
        let mut unsupported_count = 0;
        for chunk in internal.chunks(16) {
            self.inner
                .engine()
                .annotation_pages(document, revision, chunk.to_vec());
            let mut pending: HashSet<usize> = chunk.iter().copied().collect();
            let mut received = HashMap::new();
            let deadline = self.deadline()?;
            while !pending.is_empty() {
                match self.recv_event(deadline)? {
                    Event::Annotations {
                        document: id,
                        revision: event_revision,
                        page,
                        annotations,
                        truncated,
                        unsupported,
                    } if id == document && event_revision == revision && pending.remove(&page) => {
                        unsupported_count += unsupported;
                        let converted = annotations
                            .iter()
                            .map(|native| {
                                let page_external = page as u32 + 1;
                                let ordinal = native.ordinal as u32;
                                let rgb = [
                                    (native.rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                                    (native.rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                                    (native.rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                                ];
                                match &native.annotation {
                                    Annotation::Note { x, y, text, .. } => AnnotationResult {
                                        id: format!("{page_external}:{ordinal}"),
                                        kind: "note".into(),
                                        page: page_external,
                                        ordinal,
                                        x: Some(*x),
                                        y: Some(*y),
                                        text: Some(text.clone()),
                                        rects: None,
                                        rgb,
                                        opacity: native.opacity,
                                        editable: native.editable,
                                    },
                                    Annotation::Highlight { rects, .. } => AnnotationResult {
                                        id: format!("{page_external}:{ordinal}"),
                                        kind: "highlight".into(),
                                        page: page_external,
                                        ordinal,
                                        x: None,
                                        y: None,
                                        text: None,
                                        rects: Some(
                                            rects.iter().copied().map(Into::into).collect(),
                                        ),
                                        rgb,
                                        opacity: native.opacity,
                                        editable: native.editable,
                                    },
                                }
                            })
                            .collect();
                        received.insert(
                            page,
                            AnnotationsPageResult {
                                page: page as u32 + 1,
                                annotations: converted,
                                truncated,
                            },
                        );
                    }
                    Event::ReaderError {
                        document: id,
                        operation: "annotations",
                        page: Some(page),
                        message,
                    } if id == document && pending.remove(&page) => {
                        return Err(AutoError::engine_message(message));
                    }
                    _ => {}
                }
            }
            for page in chunk {
                output.push(received.remove(page).ok_or_else(|| {
                    AutoError::engine("PDF engine completed without an annotations result")
                })?);
            }
        }
        Ok(AnnotationsResult {
            revision,
            pages: output,
            unsupported_count,
        })
    }

    pub fn forms(&self) -> Result<FormsResult, AutoError> {
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        let revision = state.revision;
        let document = self.inner.document;
        let pages: Vec<usize> = (0..state.info.pages).collect();
        drop(state);
        let mut fields = Vec::new();
        for chunk in pages.chunks(16) {
            self.inner
                .engine()
                .form_pages(document, revision, chunk.to_vec());
            let mut pending: HashSet<usize> = chunk.iter().copied().collect();
            let deadline = self.deadline()?;
            while !pending.is_empty() {
                match self.recv_event(deadline)? {
                    Event::Forms {
                        document: id,
                        revision: event_revision,
                        page,
                        fields: page_fields,
                    } if id == document && event_revision == revision && pending.remove(&page) => {
                        for field in page_fields {
                            let page_external = field.id.page as u32 + 1;
                            fields.push(FormFieldResult {
                                id: format!(
                                    "{page_external}:{}:{}",
                                    field.id.field, field.id.widget
                                ),
                                page: page_external,
                                field_xref: field.id.field,
                                widget_xref: field.id.widget,
                                name: field.spec.name.clone(),
                                label: field.spec.label.clone(),
                                kind: field.spec.kind.into(),
                                rect: field.spec.rect.into(),
                                required: field.spec.required,
                                read_only: field.spec.read_only,
                                options: field.spec.options.clone(),
                                group: field.spec.group.clone(),
                                review: field.spec.review,
                                date_format: field.spec.date_format.clone(),
                                number_format: field.spec.number_format.clone(),
                                currency: field.spec.currency.clone(),
                                decimals: field.spec.decimals,
                                value: form_value_wire(&field.value, field.password),
                                export_values: field.export_values.clone(),
                                export_value: field.export_value.clone(),
                                editable: field.editable,
                                signable: field.signable,
                                authorable: field.authorable,
                                reason: field.reason.clone(),
                                detection: field.detection.as_ref().map(|detection| {
                                    DetectionConfidenceResult {
                                        score: detection.score,
                                        origin: detection.origin.into(),
                                    }
                                }),
                                password: field.password,
                                multi_select: field.multi_select,
                            });
                        }
                    }
                    Event::ReaderError {
                        document: id,
                        operation: "forms",
                        page: Some(page),
                        message,
                    } if id == document && pending.remove(&page) => {
                        self.drain_form_pages(deadline, pending);
                        return Err(AutoError::engine_message(message));
                    }
                    _ => {}
                }
            }
        }
        Ok(FormsResult { revision, fields })
    }

    pub fn render_page(
        &self,
        page: usize,
        scale: f32,
        rotation: u16,
        output: &Path,
    ) -> Result<RenderResult, AutoError> {
        if !scale.is_finite() || !(0.001..=16.0).contains(&scale) {
            return Err(AutoError::invalid_input(
                "render scale must be finite and in the range [0.001, 16]",
            ));
        }
        validate_new_output(output, "png")?;
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        let internal = external_page(&state, page)?;
        let revision = state.revision;
        drop(state);
        let document = self.inner.document;
        let operation = self.next_operation();
        let scale_milli = (scale * 1000.0).round() as u32;
        if !self.inner.engine().page_raster(
            document,
            revision,
            operation,
            internal,
            scale_milli,
            rotation,
        ) {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let deadline = self.deadline()?;
        let pixels = loop {
            match self.recv_event(deadline)? {
                Event::PageRaster {
                    document: id,
                    operation: event_operation,
                    pixels,
                    ..
                } if id == document && event_operation == operation => break pixels,
                Event::FileError {
                    document: id,
                    operation: event_operation,
                    message,
                } if id == document && event_operation == operation => {
                    return Err(AutoError::engine_message(message));
                }
                _ => {}
            }
        };
        // Encode to an invisible sibling temp file, then publish with a single
        // no-replace step so cancellation is checked at the publication
        // boundary rather than only while waiting for the raster event.
        static RENDER_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        // A temp left by a crashed process can collide after PID reuse, so
        // retry with a fresh name on AlreadyExists.
        let mut attempts = 0;
        let (temp, file) = loop {
            let temp = output.with_file_name(format!(
                ".pdfree-render-{}-{}.tmp",
                std::process::id(),
                RENDER_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
            {
                Ok(file) => break (temp, file),
                Err(error)
                    if error.kind() == std::io::ErrorKind::AlreadyExists && attempts < 16 =>
                {
                    attempts += 1;
                }
                Err(error) => {
                    return Err(AutoError::engine(format!(
                        "could not create PNG output {}: {error}",
                        output.display()
                    )));
                }
            }
        };
        let write_result = (|| -> Result<(), String> {
            let mut encoder = png::Encoder::new(file, pixels.width, pixels.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer
                .write_image_data(&pixels.rgba)
                .map_err(|e| e.to_string())?;
            writer.finish().map_err(|e| e.to_string())
        })();
        if let Err(message) = write_result {
            let _ = std::fs::remove_file(&temp);
            return Err(AutoError::engine(format!(
                "could not encode PNG output {}: {message}",
                output.display()
            )));
        }
        if self.is_cancelled() {
            let _ = std::fs::remove_file(&temp);
            return Err(AutoError::cancelled());
        }
        let published = match std::fs::hard_link(&temp, output) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Err(error),
            // Some filesystems cannot hard-link. Claim the destination with an
            // exclusive create (atomic, never replaces), then copy the bytes
            // in; remove the claim again if the copy fails.
            Err(_) => {
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(output)
                {
                    // Creation failed, so this operation never owned `output`:
                    // never unlink it.
                    Err(error) => Err(error),
                    Ok(mut claimed) => std::fs::File::open(&temp)
                        .and_then(|mut source| std::io::copy(&mut source, &mut claimed))
                        .and_then(|_| claimed.sync_all())
                        .inspect_err(|_| {
                            let _ = std::fs::remove_file(output);
                        }),
                }
            }
        };
        let _ = std::fs::remove_file(&temp);
        published.map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                AutoError::output_exists(format!("output already exists: {}", output.display()))
            } else {
                AutoError::engine(format!(
                    "could not publish PNG output {}: {error}",
                    output.display()
                ))
            }
        })?;
        Ok(RenderResult {
            revision,
            page: page as u32,
            output: output.to_path_buf(),
            width: pixels.width,
            height: pixels.height,
            scale,
            rotation,
            bytes: file_size(output),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_form_values_are_redacted() {
        assert_eq!(
            form_value_wire(&FormValue::Text("secret".into()), true),
            FormValueWire::Text {
                text: String::new(),
            }
        );
        assert_eq!(
            form_value_wire(&FormValue::Text("ordinary".into()), false),
            FormValueWire::Text {
                text: "ordinary".into(),
            }
        );
    }
}
