# ADR-0017: A navigation rail and step flows

**Status:** Accepted, implemented · **Date:** 2026-10-16

## Context

The owner asked for screens that need no scrolling, with everything placed where it is reached
quickly, and asked whether a sidebar or the header should carry the navigation. Long tasks (a
SuperAlpha run, a regular alpha from expression to simulation) were single tall pages.

## Decision

- **A left rail replaces the top bar.** Nine destinations overflowed a header below 1280 px wide,
  and the header cost 64 px of height on every screen. The rail groups screens (Run, Research,
  Portfolio, Account), carries the quota and the session at its foot, and collapses to icons.
- **Long work is a step flow.** The kit's `Stepper` shows numbered steps with a one-line summary
  each; only the current step is on screen; it slides in from the side it comes from (no motion when
  the system asks for reduced motion); any open step is one click back; the step is remembered.
- **Lists scroll inside their card**, page headers take one line, and hints become placeholders, so a
  screen fits 1440 × 900 without page scrolling.

## Consequences

- Every screen fits 1280 × 800, 1440 × 900 and 1920 × 1080 without page scrolling (measured in the
  browser preview). Settings shows one section at a time from a list; a hypothesis's plan is two
  steps (the idea, then how it will be judged).
- A step flow keeps unsaved inputs in the screen's state (and drafts in local storage), so moving
  back and forth never loses work.

## Alternatives considered

- **Keep the header, shrink it.** Saves less height and still overflows on narrow windows.
- **Tabs everywhere instead of steps.** Tabs suit independent views; steps suit an order of work with
  a summary of what each step holds.
