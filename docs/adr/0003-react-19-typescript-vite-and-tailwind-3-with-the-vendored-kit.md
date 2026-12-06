# ADR-0003: React 19, TypeScript, Vite and Tailwind 3 with the vendored kit

**Status:** Accepted (updated) · **Date:** 2026-10-12

## Context

The `autohub-ui` kit is React with a Tailwind v3 preset. The ARCHITECTURE summary said React 18; by the time the shell was built, React 19 was current and the kit works with it unchanged.

## Decision

React 19 + TypeScript (strict) + Vite + Tailwind CSS 3. The kit is vendored as source in `packages/ui` (see its README for every change). Routing is a small in-app screen switch for now; TanStack Router/Query/Table arrive with the screens that need them (Alphas, Queue).

## Consequences

- One design language for every screen; new components (`KeyValue`, `MetricDelta`, `Kbd`) follow it.
- Vendoring lets Pitwall fix accessibility (see `packages/ui/README.md`) without forking a package.
- Tailwind 4 is deferred until the kit moves.

## Alternatives considered

- **Svelte / Solid**: the kit would have to be ported.
- **Tailwind 4**: the kit ships a v3 preset.
