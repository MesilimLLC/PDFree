# Agent-facing surfaces

PDFree is being opened to local automation agents in layers. This directory is
the index for that work.

## What exists today

**Library-level automation (implemented, experimental):**

- `crates/pdfree-protocol` — versioned wire contracts shared by every future
  agent surface: request/response DTOs, a fixed inventory of stable error
  codes, operation batches, identity parsing, and JSON Schema generation. All
  page numbers are 1-based.
- `crates/pdfree-automation` — a blocking transactional facade over pdf-engine:
  password-aware sessions, read-only queries (text, search, outlines, links,
  annotations, forms, page raster), atomic mutation batches with undo/redo,
  output operations (save, save-as, rename, extract, split), offline form
  detection, digital signing and verification, platform printing, and
  cancellation/timeout semantics. Secret hygiene is contractual: passwords and
  certificate passphrases never appear in any serialized error or report.

**Command line (implemented, experimental):**

- `pdfree-cli` — a machine-first JSON command surface over
  `pdfree-automation`. Reference: [cli.md](cli.md). Guide for agents:
  [SKILL.md](../../assets/agent/pdfree/SKILL.md), also printed by
  `pdfree-cli guide`.

**MCP server (implemented, experimental):**

- `pdfree-cli mcp` — a stdio-only Model Context Protocol server that keeps a
  bounded number of documents open for one client. Reference:
  [mcp.md](mcp.md).

## What arrives in later plans

- **GUI compatibility**: inspectability and a guarded control bridge for the
  live application. Plan:
  `docs/superpowers/plans/2026-12-14-agent-gui-compatibility.md`.

The shared design spec for all three is
`docs/superpowers/specs/2026-12-14-agent-compatibility-design.md`. This index
is the stable entry point.
