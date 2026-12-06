# ADR-0002: Tauri 2 as the desktop shell

**Status:** Accepted · **Date:** 2026-10-12

## Context

The app must compile to a native executable for every desktop OS, look exactly like the `autohub-ui` design system, and keep secrets and network access out of the UI layer.

## Decision

Tauri 2 (`apps/desktop/src-tauri`), with a React web view. The web view gets a minimal capability set (`core:default` only: no file system, shell or HTTP plugins) and a strict Content-Security-Policy. All BRAIN traffic and secrets stay in Rust.

## Consequences

- Installers are small (the release binary is in the tens of MB, not ~150 MB).
- The design system is reused unchanged instead of being rebuilt in a native toolkit.
- Linux builds need WebKitGTK (`libwebkit2gtk-4.1`); CI installs it. Rendering differs slightly between WebKit (macOS, Linux) and WebView2 (Windows).
- The Rust crate and the npm packages must stay on the same Tauri minor version; the CLI refuses to bundle otherwise (seen in practice when Cargo's MSRV-aware resolver held `tauri` back at 2.11).

## Alternatives considered

- **Electron**: larger, and its Node runtime would invite secrets into JavaScript.
- **egui / iced / Slint**: native Rust, but every component of the design system would have to be rebuilt.
- **Flutter, Wails**: second language runtime or weaker security model.
