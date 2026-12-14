---
name: PDFree
description: An offline Windows PDF viewer and editor that works like a local workbench.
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
