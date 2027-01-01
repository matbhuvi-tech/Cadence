# SubToolbar

## Overview
Decoupled secondary toolbar and catalog navigation components for `CenterStage`, providing single-line entity scope tabs and responsive three-tier progressive-disclosure view controls (sort order, cover density, and filter controls popover).

## Interface
- `CatalogScopeBar` (`CatalogScopeBar.tsx`): Renders entity scope tabs (`Albums`, `Artists`, `Composers`, `Tracks`) with formatted counts and active indicators.
- `ScopeTab` (`CatalogScopeBar.tsx`): `'albums' | 'artists' | 'composers' | 'tracks'`.
- `ViewControlCluster` (`ViewControlCluster.tsx`): Responsive control cluster driven by `SubToolbarTier` (`'wide'`, `'compact'`, `'popover'`) from `hooks/useContainerBreakpoint`.
- `SortBy` (`ViewControlCluster.tsx`): `'year_desc' | 'year_asc' | 'artist_asc' | 'title_asc'`.
- `CardSize` (`ViewControlCluster.tsx`): `'compact' | 'standard' | 'large'`.

## Invariants
- `CatalogScopeBar` keeps tabs on a single horizontal line (`flex items-center ... shrink-0` on the container and `whitespace-nowrap` on tab buttons) to avoid layout wrapping or collisions.
- `ViewControlCluster` selects between full inline (`'wide'`, >= 960px), compact selector (`'compact'`, 820px–959px), and consolidated popover (`'popover'`, < 820px) modes based on `tier`.
- In `'popover'` mode, the open popover closes on outside `mousedown` or `Escape` key press.

## Side Effects
- Registers and removes `window` `mousedown` and `keydown` listeners only while the `ViewControlCluster` popover is open.
- Calls parent callbacks (`onTabChange`, `onSortChange`, `onCardSizeChange`).

## Verification
- Run: `npm test`
