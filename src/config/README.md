# config

## Overview
Runtime configuration flags and client-side feature toggles for Cadence.

## Interface
- `FEATURES` (`features.ts`): Frozen `as const` feature-flag object (`DYNAMIC_RANGE: false`, gated off until an offline TT-DR meter is implemented).

## Invariants
- Feature flags are compile-time / runtime immutable constants (`as const`) that evaluate synchronously with no async initialization.

## Side Effects
- None (pure static declarations).

## Verification
- Run: `npm test`
