# Plan: DeskDrive Dedicated Target Resolver

## Goal

Rebuild DeskDrive’s targeting and execution pipeline so it can reliably interact with desktop applications, browsers, editors and other Windows programs across different screen sizes and capture modes.

Keep Gemini Live as the conversational model responsible for understanding requests, planning actions and communicating with the user. Introduce a dedicated resolver responsible for locating controls and calculating accurate desktop coordinates.

Retire the mandatory magnified screenshot confirmation process completely.

### Recommended architecture

```text
User voice or text command
           │
           ▼
      Gemini Live
   Understand intent
           │
           ▼
  Structured action request
           │
           ▼
  DeskDrive Target Resolver
           │
           ├── Native shortcuts and commands
           ├── Windows UI Automation
           ├── Windows OCR
           └── Dedicated visual grounding model
           │
           ▼
    Target validation
           │
           ▼
    Desktop execution
           │
           ▼
    Outcome verification
           │
           ▼
    Gemini Live response
```

### Model strategy

| Responsibility | Recommended technology |
|---|---|
| Conversation | Gemini Live |
| Speech understanding | Existing Gemini Live integration |
| Action planning | Gemini Live |
| Native control discovery | Windows UI Automation |
| Text recognition | Windows OCR |
| Visual element localization | Dedicated UI grounding model |
| Coordinate calculations | Rust |
| Mouse and keyboard execution | Existing Win32 driver |
| Outcome verification | Local evidence and optional visual verification |

**Recommended grounding deployment:** Start with a configurable local OpenAI-compatible grounding endpoint using DeskDrive's existing `openai-grounding` adapter. Evaluate a UI-specialized grounding model such as UI-TARS against the regression fixtures before selecting the default model.

Keep the model configurable so users can change providers without rebuilding DeskDrive. Allow an explicitly configured cloud endpoint as an alternative. Local UI Automation and OCR must continue working without a grounding server.

### Confirmed decisions

- Keep Gemini Live for conversation and planning.
- Create an independent targeting resolver.
- Remove the mandatory magnified confirmation process.
- Prefer local targeting methods.
- Never execute an unverified model-generated coordinate estimate.
- Allow coordinates explicitly supplied by the user, subject to normal safety checks.
- Ask for clarification when no reliable target can be established.
- Preserve push-to-talk, HUD controls, capture selection and existing safety mechanisms.

## Files to change

### Dedicated resolver

Create a new resolver module inside the DeskDrive crate.

| File | Responsibility |
|---|---|
| `src-tauri/crates/deskdrive/src/resolver/mod.rs` | Resolver orchestration and fallback order |
| `src-tauri/crates/deskdrive/src/resolver/types.rs` | Requests, candidates, evidence and results |
| `src-tauri/crates/deskdrive/src/resolver/native.rs` | Native commands and accessibility targeting |
| `src-tauri/crates/deskdrive/src/resolver/ocr.rs` | Local Windows OCR and text localization |
| `src-tauri/crates/deskdrive/src/resolver/grounding.rs` | Dedicated visual grounding integration |
| `src-tauri/crates/deskdrive/src/resolver/ranking.rs` | Candidate comparison and ambiguity handling |
| `src-tauri/crates/deskdrive/src/resolver/validation.rs` | Target freshness, visibility and safety checks |
| `src-tauri/crates/deskdrive/src/resolver/diagnostics.rs` | Structured targeting diagnostics |
| `src-tauri/crates/deskdrive/src/lib.rs` | Register resolver module |

### Existing control and desktop implementation

Paths below are relative to `src-tauri/crates/deskdrive/src/`.

| File | Changes |
|---|---|
| `control/mod.rs` | Structured targeting requests and results |
| `control/work.rs` | Route desktop actions through the resolver |
| `control/motion.rs` | Execute resolved targets |
| `control/instant.rs` | Expand deterministic native shortcuts |
| `control/gate.rs` | Improve pre-execution validation |
| `control/owner.rs` | Improve recovery and failure classification |
| `control/owner/dialogue.rs` | Preserve user intent across resolution and recovery |
| `desktop/mod.rs` | More specific desktop failure types |
| `desktop/driver.rs` | Focus validation, dispatch tracking and pointer verification |
| `desktop/geometry.rs` | Shared coordinate transformations |
| `desktop/win32.rs` | Selected-window identity and foreground validation |
| `desktop/win32/automation.rs` | More reliable Windows UI Automation discovery |
| `desktop/win32/input.rs` | Preserve physical input positioning and interruption behavior |
| `debug.rs` | Resolver and execution diagnostics |
| `performance.rs` | Resolver preferences and performance measurements |

### Models and tools

Paths below are relative to `src-tauri/crates/deskdrive/src/models/`.

| File | Changes |
|---|---|
| `mod.rs` | Structured target types and model contracts |
| `routing.rs` | Independent grounding configuration |
| `brain/tools.rs` | Semantic tool arguments and validation |
| `brain/gemini_live.rs` | Remove preview workflow and improve model feedback |
| `brain/gemini_live/detail.rs` | Retire the confirmation implementation |
| `brain/chat.rs` | Align text-based targeting |
| `brain/responses.rs` | Align other supported model interfaces |
| `motor/mod.rs` | Separate target discovery from physical execution |
| `motor/grounding.rs` | Reuse existing grounding adapter and coordinate mapping |
| `verify/mod.rs` | Action-specific outcome verification |
| `verify/visual.rs` | Optional visual verification fallback |

### Application integration and settings

| File | Changes |
|---|---|
| `src-tauri/src/desk_drive/mod.rs` | Resolver initialization and status reporting |
| `src-tauri/src/desk_drive/config.rs` | Backward-compatible resolver configuration |
| `src-tauri/src/desk_drive/routes.toml` | Default model routing |
| `src-tauri/src/ocr.rs` | Reference existing Windows OCR integration and share suitable functionality |
| `src-tauri/crates/deskdrive/Cargo.toml` | Required Windows OCR API features |
| `types/browser.ts` | Shared configuration and diagnostic types |
| `frontend/src/lib/browser-client.ts` | Typed application wrappers |
| `frontend/src/features/DeskDrive/DeskDrive.page.tsx` | Resolver configuration |
| `frontend/src/features/DeskDrive/TargetingSettings.tsx` | New targeting settings component |
| `frontend/src/features/DeskDrive/PerformanceSettings.tsx` | Integrate existing targeting options |
| `frontend/src/features/DeskDrive/DeskDriveDebug.tsx` | Resolver diagnostics and filters |
| `frontend/src/features/DeskDrive/DeskDriveHud.page.tsx` | Resolution progress and clarification states |
| `frontend/src/lib/deskDriveDebugMarkdown.ts` | Improved diagnostic exports |

### Tests and documentation

- `src-tauri/crates/deskdrive/tests/resolver_suite.rs`
- `src-tauri/crates/deskdrive/tests/interactive_performance.rs`
- `src-tauri/crates/deskdrive/tests/interactive_performance/live.rs`
- `src-tauri/crates/deskdrive/tests/interactive_performance/displays.rs`
- `src-tauri/crates/deskdrive/tests/control_suite.rs`
- `src-tauri/crates/deskdrive/tests/models_brain_suite.rs`
- `src-tauri/crates/deskdrive/tests/models_motor_suite.rs`
- `src-tauri/crates/deskdrive/tests/verify_suite.rs`
- `src-tauri/crates/deskdrive/tests/routing_suite.rs`
- `docs/deskdrive-target-resolver.md`

Preserve `docs/click-errors.md` as the original failure evidence.

## Implementation

### Phase 1 — Establish the resolver architecture

- [ ] Create a dedicated `resolver` module independent of Gemini Live.
- [ ] Define a structured `TargetRequest` containing the requested action, target description, accessible label, expected control role, spatial hints and source observation.
- [ ] Define a `TargetCandidate` containing bounds, physical coordinates, discovery method, supporting evidence and match quality.
- [ ] Define a `ResolvedTarget` containing the selected candidate, capture identity, window identity, observation ID and verification requirements.
- [ ] Define separate outcomes for resolved, ambiguous, unavailable, stale, blocked and unresolved targets.
- [ ] Preserve the original user request throughout the entire resolution process.
- [ ] Separate target discovery from mouse movement and input dispatch.
- [ ] Ensure resolver operations cannot independently execute desktop input.
- [ ] Support cancellation when the user interrupts, pauses, stops or changes capture source.
- [ ] Apply the same resolver to click, hover, drag, scroll and targeted inspection where applicable.

**Acceptance criteria**

- [ ] A resolver can locate a target without moving the mouse.
- [ ] Desktop input requires a validated target or an explicit user-provided coordinate.
- [ ] Changing the conversational model does not require rewriting targeting logic.

### Phase 2 — Introduce semantic tool requests

Replace Gemini's responsibility for estimating exact coordinates with structured descriptions of the intended control.

For example, the latest failed request should produce a tool call similar to this.

```json
{
  "name": "click",
  "args": {
    "target": {
      "label": "Try again",
      "role": "button",
      "region": "left pane"
    },
    "button": "left",
    "count": 1,
    "expectedEffect": "The failed operation starts again"
  }
}
```

- [ ] Support exact control labels.
- [ ] Support descriptive targets for unlabeled controls.
- [ ] Support control roles including buttons, tabs, links, text fields, menus and checkboxes.
- [ ] Support spatial hints including left, right, top, bottom, pane and toolbar.
- [ ] Support relationships such as beside, below and inside another control.
- [ ] Preserve spatial information from the user's request instead of discarding it during label extraction.
- [ ] Accept existing `query` arguments for backward compatibility.
- [ ] Treat model-provided points as optional search hints.
- [ ] Establish explicit coordinate provenance so Gemini cannot mark a guessed point as user-supplied.
- [ ] Simplify Gemini's system instructions and tool descriptions.
- [ ] Preserve separate action and verification steps.

**Acceptance criteria**

- [ ] “Click the Try again button on the left side pane” retains all three meaningful targeting attributes.
- [ ] “Click the Steps Recorder tab” produces a named tab request.
- [ ] “Click the plus button beside the current tab” produces a relational target.
- [ ] Gemini can request actions without calculating screen coordinates.

### Phase 3 — Improve native commands and Windows UI Automation

The current implementation already supports Windows UI Automation, but it has restrictive lookup limits and can return an undifferentiated failure.

- [ ] Preserve and improve the current native shortcut implementation.
- [ ] Handle predictable browser actions through validated keyboard shortcuts when appropriate.
- [ ] Respect explicit requests for physical mouse interaction.
- [ ] Search the intended window's accessibility tree.
- [ ] Prioritize exact accessible names and compatible control types.
- [ ] Normalize capitalization, whitespace, accelerator labels and common presentation suffixes.
- [ ] Distinguish an existing tab named “New Tab” from the button that creates a tab.
- [ ] Recognize that “Styles tab” can refer to a tab exposing the accessible name “Styles.”
- [ ] Support actionable parent controls whose text resides in a child element.
- [ ] Use window regions and parent containers to disambiguate duplicate labels.
- [ ] Replace the existing blanket rejection of accessibility trees containing more than 600 elements with bounded, targeted discovery.
- [ ] Review the current 180 ms accessibility lookup budget and make it measurable and configurable.
- [ ] Return specific reasons for lookup failure, timeout, ambiguity or unsupported controls.
- [ ] Revalidate cached accessibility elements before execution.
- [ ] Preserve checks for disabled, hidden, obscured and protected controls.

**Acceptance criteria**

- [ ] Named controls can resolve without model-generated coordinates.
- [ ] Large accessibility trees remain searchable within a bounded deadline.
- [ ] Duplicate labels do not result in arbitrary clicks.
- [ ] Windows UI Automation failures identify their actual cause.

### Phase 4 — Add local Windows OCR targeting

The application already uses Windows OCR in `src-tauri/src/ocr.rs`. Extend the relevant functionality to return word locations for DeskDrive.

- [ ] Use the existing Windows OCR technology.
- [ ] Enable the necessary Windows API features in the DeskDrive crate or expose a shared OCR interface.
- [ ] Process the current observation directly in memory.
- [ ] Avoid writing screenshots to disk or modifying the clipboard during targeting.
- [ ] Return recognized words, line groupings and bounding rectangles.
- [ ] Combine adjacent words into complete labels such as “Try again” and “Steps Recorder.”
- [ ] Normalize whitespace, punctuation and capitalization.
- [ ] Prefer exact text matches.
- [ ] Restrict searches using the requested region where possible.
- [ ] Resolve the center of the matching text or its enclosing actionable control.
- [ ] Convert OCR coordinates back into the original capture and physical desktop coordinate systems.
- [ ] Cache OCR results for unchanged observations.
- [ ] Handle missing OCR language support gracefully.
- [ ] Record OCR timing, candidate counts and rejection reasons.

**Acceptance criteria**

- [ ] “Try again” resolves when the words are returned as separate OCR entries.
- [ ] A left-pane instruction selects the matching left-pane candidate when an equivalent right-pane label exists.
- [ ] OCR works with window captures, ultrawide monitors and nonzero desktop origins.
- [ ] OCR targeting does not overwrite the clipboard.
- [ ] Unavailable OCR falls through to the next supported method.

### Phase 5 — Integrate a dedicated visual grounding model

Use the existing grounding implementation as the foundation for identifying controls that cannot be reliably located through native APIs or OCR.

- [ ] Introduce an independent grounding profile in the model configuration.
- [ ] Keep conversational, grounding and verification model responsibilities separate.
- [ ] Reuse `models/motor/grounding.rs` and its existing image-region support.
- [ ] Support a local OpenAI-compatible grounding endpoint.
- [ ] Evaluate a UI-specialized grounding model against representative desktop controls.
- [ ] Validate provider response formats before accepting their coordinates.
- [ ] Send the relevant image region and semantic target description.
- [ ] Preserve native image aspect ratio.
- [ ] Allow internal region refinement when useful without initiating a Gemini confirmation conversation.
- [ ] Request a target bounding rectangle where supported.
- [ ] Validate returned points against the capture region, requested role and available supporting evidence.
- [ ] Handle model timeouts, invalid responses and unavailable endpoints.
- [ ] Prevent silent transmission to an unconfigured cloud provider.
- [ ] Keep native and OCR targeting operational without a dedicated model.
- [ ] Expose grounding availability and connection status in settings.

**Acceptance criteria**

- [ ] Unlabeled icons can be resolved by the configured grounding provider.
- [ ] Grounding results cannot escape the selected capture area.
- [ ] Unavailable grounding services do not terminate the DeskDrive session.
- [ ] A model-generated position alone cannot bypass required target validation.
- [ ] No software installation or model download is performed automatically.

### Phase 6 — Implement candidate ranking and ambiguity handling

Use evidence from multiple targeting methods to select the intended control.

| Evidence | Priority |
|---|---|
| Validated native command matching the requested action | Highest |
| Unique accessible name and matching control role | Very high |
| Accessibility and OCR agreement | Very high |
| Unique exact OCR match in the requested region | High |
| Grounding result supported by independent evidence | High |
| Ambiguous label or conflicting candidates | Clarification required |
| Unsupported Gemini coordinate estimate | Never execute |

- [ ] Rank candidates according to label accuracy, control role, visibility, region and supporting evidence.
- [ ] Prefer deterministic matches before invoking expensive model requests.
- [ ] Reject candidates outside the selected window or monitor.
- [ ] Reject unsafe or obscured candidates.
- [ ] Detect disagreement between accessibility, OCR and grounding results.
- [ ] Use a bounded resolution deadline.
- [ ] Avoid repeatedly calling the same method with identical inputs.
- [ ] Ask a specific clarification question when candidates remain ambiguous.
- [ ] Permit explicit user-provided coordinates through the existing safety checks.
- [ ] Avoid arbitrary confidence percentages until calibrated against actual regression fixtures.

**Acceptance criteria**

- [ ] Conflicting candidates cannot cause an automatic guess.
- [ ] Repeated ambiguous requests do not trigger endless retries.
- [ ] An unresolved target produces a useful explanation and no mouse input.

### Phase 7 — Retire magnified Gemini confirmation

Remove the existing confirmation workflow that has repeatedly caused malformed tool calls and inconsistent coordinates.

- [ ] Remove `confirm_click` from Gemini's tool declarations.
- [ ] Remove `detail_id` from the active targeting protocol.
- [ ] Retire `models/brain/gemini_live/detail.rs`.
- [ ] Remove preview-specific timers, pending state and retry counters.
- [ ] Remove preview-specific video scheduling and frame suppression.
- [ ] Remove mandatory 800×400 preview generation.
- [ ] Remove mandatory 2× image magnification.
- [ ] Remove Gemini instructions requesting close-up coordinate confirmation.
- [ ] Replace preview retries with resolver-specific recovery.
- [ ] Reject obsolete confirmation calls safely without performing input.
- [ ] Preserve ordinary screenshot inspection and post-action verification.
- [ ] Preserve internal grounding crops where they improve machine localization.
- [ ] Update existing tests that currently require a preview exchange.

**Acceptance criteria**

- [ ] Normal click requests no longer require a second Gemini tool call.
- [ ] No `detail_id` or `confirm_click` declarations appear in new Gemini sessions.
- [ ] Gemini receives the final action result following resolution and execution.
- [ ] An unsuccessful lookup cannot fall back to an unverified click.

### Phase 8 — Fix focus validation and stale observations

The latest investigation identified a stale observation rejection before mouse input was dispatched. The existing error message combines several independent failure conditions.

- [ ] Split stale-observation failures into specific categories.
- [ ] Distinguish monitor geometry changes from foreground-window changes.
- [ ] Distinguish expired observations from invalidated capture selections.
- [ ] Track selected window identity using HWND and process ID.
- [ ] Track the intended application independently of temporary HUD focus.
- [ ] Detect DeskDrive's own HUD, picker and overlay interactions.
- [ ] Restore intended focus only when appropriate for a user-authorized action.
- [ ] Revalidate the intended foreground window after restoration.
- [ ] Avoid invalidating an otherwise stable target solely because the window title changed.
- [ ] Preserve strict checks for changes in application identity, position, size or actionable target content.
- [ ] Recalculate target coordinates from a fresh observation when the selected window moves.
- [ ] Preserve the existing local pixel validation before mouse-down.
- [ ] Distinguish pre-dispatch cancellations from failures after input has begun.
- [ ] Allow bounded automatic recovery only when no input was dispatched.
- [ ] Never automatically repeat an action with an uncertain delivery state.

Proposed diagnostic categories:

| Category | Meaning |
|---|---|
| `window_changed` | Intended application identity changed |
| `focus_changed` | Another application received focus |
| `window_moved` | Selected window geometry changed |
| `monitor_changed` | Display configuration changed |
| `capture_changed` | User selected another capture source |
| `target_changed` | Intended control changed before execution |
| `observation_expired` | Required observation is unavailable |
| `pointer_mismatch` | Actual pointer did not reach the intended location |
| `partial_dispatch` | Input may already have occurred |

**Acceptance criteria**

- [ ] HUD interaction cannot silently redirect desktop input.
- [ ] A harmless title update does not automatically invalidate a stable target.
- [ ] A genuine foreground-window change blocks unsafe execution.
- [ ] Every stale rejection records its specific cause.
- [ ] No safety check is globally disabled to improve the apparent success rate.

### Phase 9 — Improve execution and outcome verification

Separate successful input delivery from successful task completion.

- [ ] Record target resolution before dispatch.
- [ ] Record requested and observed physical pointer coordinates.
- [ ] Revalidate target identity immediately before mouse-down.
- [ ] Track mouse movement, button-down and button-up independently.
- [ ] Capture a fresh observation after execution.
- [ ] Define action-specific expected outcomes.
- [ ] Use accessibility state changes where available.
- [ ] Use OCR differences and localized visual evidence where appropriate.
- [ ] Use optional visual verification when deterministic evidence is insufficient.
- [ ] Prevent Gemini from announcing completion before verification.
- [ ] Distinguish confirmed, rejected, unverified and partially executed outcomes.
- [ ] Maintain bounded settling time for asynchronous application updates.

Examples:

| User request | Expected verification |
|---|---|
| Open a new tab | An additional tab or new-tab view appears |
| Select Steps Recorder | The requested tab becomes active |
| Click Try again | Retry begins, the error state changes or another expected response appears |
| Focus a text field | The intended editor receives keyboard focus |
| Enable a checkbox | The checkbox exposes its checked state |
| Open a menu | The expected menu becomes visible |

**Acceptance criteria**

- [ ] Mouse delivery alone cannot produce a confirmed-success response.
- [ ] An unrelated screen animation cannot establish success.
- [ ] Failed verification produces an honest explanation.
- [ ] Repeated clicks cannot occur automatically after uncertain delivery.

### Phase 10 — Improve DeskDrive diagnostics

Extend the current debug interface so future failures can be diagnosed from a single Markdown export.

- [ ] Include resolver requests in the default debug timeline.
- [ ] Include native control lookup results and rejection reasons.
- [ ] Include OCR lookup results and candidate bounds.
- [ ] Include grounding requests and responses.
- [ ] Include selected targeting method and supporting evidence.
- [ ] Include capture origin, dimensions and display scaling.
- [ ] Include target coordinates in image and desktop pixels.
- [ ] Include foreground validation results.
- [ ] Include specific stale-observation reasons.
- [ ] Include requested and observed pointer positions.
- [ ] Include whether mouse-down and mouse-up occurred.
- [ ] Include verification evidence and final outcome.
- [ ] Include elapsed time for each resolver stage.
- [ ] Preserve checkbox selection and Shift-click range selection.
- [ ] Include all relevant diagnostics in Markdown exports.
- [ ] Keep sensitive values, raw image data and audio excluded from text exports.
- [ ] Add a compact failure summary to reduce the need to inspect repeated Gemini setup declarations.

Example diagnostic output:

```text
Request
Click the Try again button on the left side pane

Capture
Window — 1257×760
Origin — (506, 176)

Target resolution
Windows UI Automation — No matching control
Windows OCR — One matching label
Grounding — Not required
Selected method — OCR
Target bounds — (illustrative coordinates)

Validation
Window identity — Passed
Foreground — Passed
Target visibility — Passed

Execution
Mouse movement — Confirmed
Mouse down — Confirmed
Mouse up — Confirmed

Verification
Retry state appeared
Outcome — Confirmed
```

**Acceptance criteria**

- [ ] A single exported failure identifies the stage where execution stopped.
- [ ] The export distinguishes unresolved targets from rejected input.
- [ ] The export indicates whether a click actually occurred.
- [ ] Existing debug functionality remains available.

### Phase 11 — Add targeting settings and HUD feedback

Create a dedicated **Targeting** section in DeskDrive settings.

| Setting | Proposed default |
|---|---|
| Native application shortcuts | Enabled |
| Windows UI Automation | Enabled |
| Windows OCR | Enabled when available |
| Dedicated grounding | Automatic when configured |
| Grounding provider | Local OpenAI-compatible endpoint |
| Require verified targets | Enabled |
| Validate foreground window | Enabled |
| Verify action outcomes | Enabled |
| Ask when ambiguous | Enabled |
| Resolver diagnostic details | Enabled during debug capture |

- [ ] Add grounding endpoint and model configuration.
- [ ] Show availability for accessibility, OCR and grounding.
- [ ] Provide a connection test without automatically downloading models.
- [ ] Explain unavailable targeting methods.
- [ ] Preserve existing saved model routes.
- [ ] Preserve existing user preferences through compatible defaults and migrations.
- [ ] Avoid duplicating existing accessibility and click-validation settings.
- [ ] Display meaningful resolver activity in the HUD.
- [ ] Keep the HUD responsive while OCR and grounding run.
- [ ] Preserve capture-source hover previews and microphone controls.

Proposed HUD activity messages:

- Finding control
- Checking window controls
- Reading screen text
- Locating visual target
- Checking focus
- Clicking
- Verifying result
- Waiting for clarification

**Acceptance criteria**

- [ ] Users can identify which targeting methods are available.
- [ ] Existing installations load without configuration changes.
- [ ] The default resolver works with locally available methods.
- [ ] Changing model configuration does not require rebuilding the application.

### Phase 12 — Regression fixtures and performance

Create repeatable tests based on the actual failures encountered during development.

- [ ] Add synthetic fixtures matching the original 2560×1080 ultrawide monitor.
- [ ] Add the 1516×1039 window at desktop origin `(1044, 0)`.
- [ ] Add the 1257×760 window at desktop origin `(506, 176)`.
- [ ] Reproduce the original 353-pixel horizontal targeting error.
- [ ] Reproduce the failed “Try again” named-control lookup.
- [ ] Reproduce the incorrect center-of-preview confirmation.
- [ ] Reproduce repeated missing confirmation IDs and verify the retired protocol cannot cause the previous failure.
- [ ] Add duplicate-label, hidden-control and disabled-control fixtures.
- [ ] Add multi-monitor fixtures with negative desktop coordinates.
- [ ] Add mixed-DPI and resized capture fixtures.
- [ ] Add stale focus and changed geometry fixtures.
- [ ] Add cancellation and interruption tests.
- [ ] Measure resolver latency by method.
- [ ] Measure verified success, unresolved targets, incorrect targets and prevented unsafe actions independently.

Proposed performance targets, subject to measurements on the actual hardware:

| Operation | Target |
|---|---:|
| Cached native lookup | Under 50 ms |
| Standard accessibility lookup | Under 300 ms |
| Local OCR lookup | Under 750 ms |
| Dedicated grounding | Under 2.5 seconds |
| Maximum automatic resolution attempts | 2 |
| Incorrect clicks in deterministic regression fixtures | 0 |

## Risks

| Risk | Mitigation |
|---|---|
| A dedicated model requires significant local computing resources | Keep the provider configurable and benchmark before selecting a default |
| Windows OCR language support is unavailable | Report availability and continue with other methods |
| Applications expose incomplete accessibility information | Use OCR and visual grounding fallbacks |
| Several controls share the same label | Use roles, regions and parent relationships, then ask when ambiguous |
| Grounding providers return incompatible coordinate formats | Validate provider-specific responses and test transformations |
| HUD interaction changes foreground focus | Track intended application identity and revalidate before input |
| Screen content changes during resolution | Bind candidates to observations and perform a final target check |
| Removing magnified confirmation reduces fallback options | Complete resolver integration before retiring the old protocol |
| Verification cannot establish success | Report uncertainty and prevent blind repetition |
| Additional processing increases latency | Use ordered fallbacks, caching, deadlines and cancellation |
| Existing settings contain older routing configurations | Apply compatible defaults while preserving saved values |
| Screenshots contain private information | Prefer local processing and require explicit remote-provider configuration |

### Assumptions and unresolved decisions

- Gemini Live remains the default conversational provider.
- The existing `direct` motor remains available for executing validated positions.
- Grounding becomes an independently configurable discovery capability.
- The initial implementation targets Windows.
- The exact dedicated grounding model and hardware requirements will be decided through measured evaluation.
- No additional model, runtime, OCR language pack or software is installed automatically.
- The resolver must remain useful when only native accessibility and OCR are available.
- The current read-only mode permits planning and repository inspection only. Implementation and runtime testing remain pending.

## Verification

### Automated checks

- [ ] Run the registered **Typescript Check** task after frontend and shared type changes.
- [ ] Run the offline Rust application check.
- [ ] Run the DeskDrive library tests.
- [ ] Run the new resolver test suite.
- [ ] Run `control_suite`.
- [ ] Run `interactive_performance`.
- [ ] Run `models_brain_suite`.
- [ ] Run `models_motor_suite`.
- [ ] Run `verify_suite`.
- [ ] Run `routing_suite`.
- [ ] Run the applicable Windows platform tests.
- [ ] Run Cargo Audit if dependencies change and the permitted environment supports it.
- [ ] Verify existing settings and model routes remain loadable.
- [ ] Verify the retired confirmation protocol is absent from new Gemini tool declarations.
- [ ] Review the final diff for unrelated modifications.

### Native application verification

- [ ] Inspect both development task states and reuse the active native application.
- [ ] Verify the rebuilt application through Passage after Rust changes.
- [ ] Confirm resolver availability is displayed correctly in settings.
- [ ] Confirm native control discovery works independently of grounding.
- [ ] Confirm OCR discovery works independently of Gemini.
- [ ] Confirm grounding failures return a useful explanation.
- [ ] Confirm the debug timeline includes all relevant targeting events.
- [ ] Confirm Markdown export preserves resolver evidence.
- [ ] Confirm HUD hover previews do not interfere with target selection.
- [ ] Confirm push-to-talk still interrupts the agent and releases microphone capture.
- [ ] Confirm pausing and stopping immediately cancel pending resolution.

### Real-world targeting acceptance

- [ ] Open a new browser tab using a standard shortcut.
- [ ] Physically click the New Tab button when explicitly requested.
- [ ] Select the Steps Recorder tab.
- [ ] Select the Styles tab.
- [ ] Click the Try again button in the left pane.
- [ ] Locate an unlabeled toolbar icon through visual grounding.
- [ ] Select the correct control when duplicate labels exist.
- [ ] Repeat tests on the 2560×1080 monitor.
- [ ] Repeat tests using individual window capture.
- [ ] Repeat tests with offset and resized windows.
- [ ] Test an unavailable target and confirm no click occurs.
- [ ] Test an ambiguous target and confirm DeskDrive requests clarification.
- [ ] Test a foreground-window change immediately before execution.
- [ ] Confirm no false success announcement occurs after a blocked action.

### Completion criteria

- [ ] All desktop targeting paths use the dedicated resolver.
- [ ] Gemini Live no longer requires magnified click confirmation.
- [ ] Native controls, OCR and dedicated grounding work as independent targeting methods.
- [ ] Unverified model-generated coordinates cannot trigger desktop clicks.
- [ ] Every attempted action has a traceable resolution, validation, execution and verification outcome.
- [ ] The original reported targeting failures are covered by regression tests.
- [ ] Existing DeskDrive functionality remains operational.
- [ ] Live model accuracy is measured separately from simulated test results.