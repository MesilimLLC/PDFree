---
name: PDFree
description: An offline desktop PDF viewer and editor that works like a local workbench.
colors:
  window-background: "#f5f7fa"
  window-background-dark: "#0b1220"
  surface: "#ffffff"
  surface-dark: "#16202e"
  surface-alt: "#f4f6f9"
  surface-alt-dark: "#111a26"
  canvas: "#e6ebf1"
  canvas-dark: "#0e1622"
  border: "#dbe3ec"
  border-dark: "#2b3a4d"
  text-primary: "#223b54"
  text-primary-dark: "#e6edf5"
  text-secondary: "#526171"
  text-secondary-dark: "#9db0c3"
  accent: "#146bca"
  accent-dark: "#5aa2e8"
  warning-background: "#fff8e8"
  warning-background-dark: "#3a2f14"
  warning: "#805715"
  warning-dark: "#f0c36d"
  page: "#ffffff"
  scrim: "#172b4d70"
  selection: "#3a8de65c"
  highlight-yellow: "#ffda326b"
  note: "#ffe475"
  review: "#d68c00"
  apple-border: "#3a3a3c"
  apple-control: "#3a3a3c"
typography:
  wordmark:
    height: "20px"
    width: "92px"
    note: "Custom SVG lettering, no font dependency"
  title:
    fontSize: "20px"
    fontWeight: 700
  dialog-title:
    fontSize: "21px"
    fontWeight: 600
  display:
    fontSize: "25px"
    fontWeight: 600
  body:
    fontSize: "14px"
    fontWeight: 400
  label:
    fontSize: "12px"
    fontWeight: 400
rounded:
  sm: "4px"
  md: "8px"
spacing:
  xs: "4px"
  s: "8px"
  m: "12px"
  l: "16px"
  modal: "20px"
components:
  toolbar-bar:
    backgroundColor: "{colors.surface}"
    height: "44px"
  status-bar:
    backgroundColor: "{colors.surface}"
    height: "32px"
  floating-search:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.md}"
    padding: "8px"
    height: "44px"
  modal-dialog:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.md}"
    padding: "20px"
  viewport:
    backgroundColor: "{colors.canvas}"
  page-sheet:
    backgroundColor: "{colors.page}"
macos:
  colors:
    window-background: "#1e1e1e"
    window-background-light: "#ececec"
    surface: "#292929"
    surface-light: "#f6f6f6"
    surface-alt: "#242424"
    surface-alt-light: "#f0f0f0"
    canvas: "#191919"
    canvas-light: "#e2e2e2"
    border: "#3a3a3c"
    border-light: "#d4d4d6"
    action-border: "#5a5a5c"
    action-border-light: "#c6c6c8"
    text-primary: "#f5f5f7"
    text-primary-light: "#1d1d1f"
    text-secondary: "#a1a1a6"
    text-secondary-light: "#6e6e73"
    accent: "#0a84ff"
    accent-light: "#007aff"
    control: "#3a3a3c"
    control-light: "#ffffff"
    control-hover: "#454547"
    control-hover-light: "#f2f2f2"
    control-pressed: "#545456"
    control-pressed-light: "#e5e5e5"
    accent-soft: "#0a84ff33"
    accent-soft-light: "#007aff1f"
  typography:
    body:
      fontSize: "13px"
      fontWeight: 400
    label:
      fontSize: "11px"
      fontWeight: 400
  rounded:
    sm: "6px"
    md: "10px"
---

# Design System: PDFree

<!-- impeccable:design-map -->
Name: PDFree
Colors: primary: accent #146bca; neutral: text-primary #223b54; warning: warning #805715; primary: accent-dark #5aa2e8; neutral: text-primary-dark #e6edf5; neutral: canvas #e6ebf1
Type sizes: title 20px, dialog-title 21px, display 25px, body 14px, label 12px
Spacing: xs 4px, s 8px, m 12px, l 16px, modal 20px
Radius: sm 4px, md 8px
North Star: "The Local Workbench"
Rules:
- The Page Is Always White Rule. The document page is #ffffff in both modes.
- The Working Blue Rule. Workbench Blue marks what the user is working on: focus, selection, and the wordmark.
- The Two Sizes Rule. Body and label carry almost all of the interface.
- The Tonal Step Rule. Depth is a change in surface value, not a shadow.
Don't:
- Don't add drop shadows to panels, dialogs or the page.
- Don't use gradients or a bright marketing palette.
- Don't imply that a file is uploaded or leaves the machine, in copy or in visuals (see the cloud upload anti-reference in Overview).
- Don't use the amber Warning colours for decoration.
- Don't add a third intermediate type size.
- Don't add new emoji icons.
Do:
- Do keep the page #ffffff in both modes (see The Page Is Always White Rule).
- Do reserve Workbench Blue for focus, selection and the wordmark (see The Working Blue Rule).
- Do create depth with a tonal step between surfaces, never with a drop shadow.
- Do keep body text at 14px and labels at 12px, and use display or title sizes only for headings.
- Do make a new panel resizable from its inner edge, within its documented min and max width.
- Do keep modal decisions to the smallest set of buttons the choice needs.
Components (9): Buttons, Toolbar rows, Floating search, Modal dialogs, Status bar, Toolbar button, Modal dialog, Form field overlay, Page sheet
Map: assets/signatures/Caveat.ttf
Full: .impeccable/design-full.md (read a section when you need its detail)

## macOS adaptation

macOS keeps the workbench structure but speaks the platform's visual language:

- The window uses the native title bar and traffic lights. Cupertino is the Slint widget style; Windows and Linux keep Fluent and the custom caption.
- Apple light uses `#ececec` for the window, `#f6f6f6` for toolbars, `#e2e2e2` for the canvas, `#1d1d1f` for text, and system blue `#007aff`. Dark uses `#1e1e1e`, `#292929`, `#191919`, `#f5f5f7`, and `#0a84ff` respectively.
- Body and label type follow macOS at 13px and 11px. Control radii are 6px and 10px; the existing toolbar geometry is preserved.
- Rename remains available as a toolbar action because the native title bar replaces the editable custom caption.
- The page stays white, controls stay offline, and depth remains tonal rather than shadowed.
