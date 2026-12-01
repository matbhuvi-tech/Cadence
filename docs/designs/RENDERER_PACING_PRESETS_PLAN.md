# Renderer Pacing Presets

Give users clear Ethernet and Wi-Fi recommendations for a selected renderer while preserving their saved pacing values until they choose a recommendation. Users can edit and save one pacing configuration per renderer per engine; calibration remains available to update recommendations.

## In scope

- Show the selected renderer’s saved pacing settings when the settings view opens. Renderer settings belong to the renderer and engine, not to a network link type.
- Provide **Ethernet Recommended values** and **Wi-Fi Recommended values** actions. Each action loads that link’s recommended values from JSON into the editable form and replaces the values currently shown there.
- Make these seven pacing fields editable: **Initial overfeed multiplier**, **Max overfeed multiplier**, **Cruise lock on fill/backoff**, **Retransmission only backoff**, **Window dip threshold**, **Initial lead target**, and **Initial fill lead**. Keep **Initial fill multiplier** fixed at `1.18`.
- Add mouse-over help for **Initial lead target** and **Initial fill lead** to explain their different roles in pacing and initial buffer fill.
- Add a **Save** action. Saving writes the edited values as the renderer’s one active configuration in the database. A human-saved configuration takes precedence until the user loads another recommendation and saves it.
- Keep `calibrate-renderer.sh` as an on-demand diagnostic and tuning tool. A calibration result updates only the recommendation for the link type measured; it does not silently overwrite the renderer’s saved configuration.
- Apply saved changes to active playback when the engine safely supports a live pacer update. Otherwise apply them to the next playback. If deferring is unsupported, ask the user to restart the engine.
- Keep the current renderer selection and engine connection as the context for viewing, loading, and saving settings.

## Design

The two recommendation buttons are templates, not separate persistent renderer profiles. The renderer has one saved pacer configuration. The recommendation JSON supplies values when requested; loading a recommendation changes the form, and only Save changes the database value.

The editor exposes seven values: initial overfeed multiplier, maximum overfeed multiplier, cruise lock on fill or backoff, retransmission only backoff, relative send-window dip threshold, initial lead target, and initial fill lead. Initial fill multiplier remains fixed at `1.18`. Mouse-over help explains the distinction between the initial lead target and initial fill lead.

| User action | Result |
|---|---|
| Open pacing settings | Load the selected renderer’s saved database values. |
| Click Ethernet or Wi-Fi recommendation | Load that link’s current recommended JSON values into the form, replacing displayed edits. |
| Edit fields | Change the unsaved form only. |
| Save | Persist the form as the renderer’s saved configuration and apply it now, next playback, or after restart according to engine capability. |
| Run calibration | Use capture evidence to update the recommendation for the measured link. Existing saved renderer values remain until the user loads and saves a recommendation. |

## Existing behavior and constraints

- `docs/UPNP_PACER_PROFILES.md` documents `renderer-profiles.json` at `%LOCALAPPDATA%\\CadenceEngine\\renderer-profiles.json` on Windows and `/var/lib/cadence/renderer-profiles.json` on Linux/TrueNAS, loaded once at engine startup.
- The calibration tool generates link-specific candidate configs in `tools/renderer-calibration/calibrate.py`; wired and Wi-Fi candidates currently differ in pacing policy and lead values.
- The Core pacer supports wired safeguards such as retransmission backoff and relative send-window dip detection. Relevant implementation is in `src-tauri/src/core_runtime/upnp_session.rs`.
- A database-backed settings path and safe runtime update behavior need implementation research. The existing startup-only JSON load means a UI save cannot be assumed to affect an already-running stream without a new engine command or a documented fallback.

## Proposed implementation sequence

1. **Confirm settings ownership and runtime contract.** Trace the selected renderer identity, engine database/state, profile resolution, and active pacer lifetime. Define a renderer-scoped read/write operation and determine whether the current pacer can accept a safe update. Keep playback-time disk I/O and blocking work out of the audio delivery path.
2. **Define recommendation loading.** Expose Ethernet and Wi-Fi recommendation values from the JSON source to the settings view. Ensure calibration updates only the measured link’s recommendation and does not mutate the saved renderer configuration.
3. **Build the settings interaction.** Load the selected renderer’s saved values on entry, load recommendations only on button click, allow edits, and persist only on Save. Show clear saved/applied/deferred/restart-required feedback.
4. **Apply changes safely.** Apply to the active pacer if supported; otherwise mark for next playback. If the engine cannot defer safely, prompt for restart. Do not write configuration files from the playback thread.
5. **Document calibration and user control.** Explain that recommendations are templates, saved settings are renderer-specific, and custom calibration is optional troubleshooting.

## Acceptance criteria

- A renderer’s saved values appear when its settings are opened, regardless of link type or differences from recommended values.
- Clicking a recommendation replaces the form values with that recommendation; navigating to settings alone never replaces saved values.
- Exactly seven pacing fields are editable; Initial fill multiplier remains fixed at `1.18`. The two lead fields have mouse-over explanations.
- Unsaved edits do not change the database or active pacing.
- Save stores one renderer-scoped configuration and reports whether it applied immediately, will apply next playback, or requires restart.
- Calibrating wired updates only the wired recommendation; calibrating Wi-Fi updates only the Wi-Fi recommendation. Neither overwrites the renderer’s saved values without a user loading and saving the recommendation.
- Profile selection and updates remain scoped to the currently selected engine and renderer.

## Open questions

- None from the planning discussion. The implementation must verify whether live update and deferred application are supported by the current engine; the agreed fallback is a restart prompt if deferral is unavailable.
