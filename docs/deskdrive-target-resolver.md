# DeskDrive target resolver

Gemini Live plans actions. For an explicit mouse click it can request a control in one call.

```json
{"name":"click","args":{"target":{"label":"Try again","role":"button","region":"left pane"},"expectedEffect":"Retry begins"}}
```

Use `description` for an icon. Use `relation` with an `anchor` to express beside, below or inside. Legacy `query` still names a control. A point from a model is a hint and cannot authorize Win32 input, including when wrapped in a bounds query. An exact typed command such as `click at 1783, 19` specifies physical desktop pixels and goes through local review. `click here` uses the observed pointer. Ask for a new tab to use the focused browser shortcut. Ask for a physical click to target the button.

## New tabs in ce-automator

DeskDrive checks that the foreground handle belongs to this process and maps to a browser window with an active tab. For Ctrl+T or a physical New tab button click, it compares the tab IDs in the same window before and after input. Confirmation requires one additional tab, all previous tabs still present and the new tab active. This also works when two consecutive new tabs have identical titles. A busy tab list or a foreground change can leave the outcome unverified. Do not repeat an uncertain click.

The host supplies only tab IDs. The HUD and auxiliary windows have no browser tab strip and cannot qualify through this check.

## Form fields and inspection

For a field near the bottom of the active window, request `{"label":"Description","role":"text field","region":"bottom"}`. DeskDrive also recognizes simple phrases such as "description input field towards the bottom of the page" when the label is missing. It keeps explicit labels and uses the original description for visual grounding. A position hint narrows the search to the relevant half of the visible capture.

Windows UI Automation checks the field name or its linked caption and whether the control is writable. A static label alone cannot authorize a click. If the resolver cannot distinguish the field, supply its visible label and region.

A successful `inspect` refreshes the observation. Its Live response uses the category `inspected`. It sends no desktop input and leaves pending click verification intact.

## Live feedback after a failed action

While an action is pending, DeskDrive withholds generated audio and text. If the resolver rejects input or cannot confirm a click, the HUD shows a local explanation in place of the model's reply. A successful inspection alone cannot clear this restriction. A verified correction or a fresh user request allows normal replies again. Keyboard input still requires the intended editor to be verified.

## Editor targeting

Select a file with `{"label":"plan.md","role":"tab"}`. Use the visible filename. A legacy matching file path never authorizes opening a file. Conflicting labels are rejected and selectors are never evaluated.

For a visible line use `{"label":"# 1. Overall comparison","role":"editor text","region":"top"}`. OCR can propose a location even when it misses Markdown numbering. Windows UI Automation must confirm the full line at that point in a writable editor. After the click, DeskDrive checks for a collapsed caret on the same literal line. A missing text range or unverifiable selection blocks dependent keyboard input. Caret verification alone does not establish that an edit succeeded.

If a line is absent and no input was sent, Live can request one named tab click to restore the missing prerequisite. Ambiguity, blocked controls and uncertain delivery still require clarification.

## Discovery

The control owner binds a request to a captured frame, window, generation and cancellation token. The resolver has no input backend. It searches the foreground window inside the selected capture, then tries recognized text and finally optional visual grounding. Both drag endpoints must resolve before input begins. Region filters are relative to the intersection of the active window and capture. A matched center is converted to physical pixels once, including negative origins. No Gemini preview handshake is used.

Windows UI Automation checks actionable roles, visibility, enabled and password state, rectangle and hit identity. The default search budget is 300 ms. Windows OCR operates on the in-memory frame, joins adjacent words on the same line and converts bounds using the actual image dimensions. The cache holds one frame identity. The default OCR time limit is one second. Grounding is limited to 2.5 seconds within a five-second target deadline. A visual prediction requires independent evidence from a control hit test. If controls cannot be distinguished, DeskDrive asks for a more specific label or location.

## Settings

Open DeskDrive settings and select Targeting. Windows OCR uses installed language support. Manage UI Automation, cache duration and click validation in Performance. Apply changes for the next session. Existing model routes continue to load.

For optional visual localization, enter a loopback OpenAI-compatible endpoint and model name. Leave either blank to disable grounding. Test connection sends a text request only. It does not measure visual accuracy. Remote HTTPS requires explicit opt-in and receives target images. URLs with embedded credentials, query strings or fragments are rejected. Nothing is installed or downloaded. No model is selected by default.

### Testing icon localization

With the DeskDrive session stopped, open **DeskDrive → Targeting**. Enter an endpoint and model, then choose **Test icons**. This uses the current form values without saving them. It sends five generated 640 × 240 toolbar images through the grounding adapter. It does not send desktop screenshots, move the pointer or select a default provider.

The first four requests ask for Search, Close, Add and Minimize. A hit requires a point inside the requested button after mapping from image to desktop pixels. The fifth asks for a missing Trash icon. Returning a position for it counts as a false positive. Each row shows elapsed time including request and image processing. An error can indicate an unavailable endpoint, a timeout or an incompatible response.

Compare providers on the same cases. Record desktop tests separately because these images do not exercise foreground checks, control accessibility, click delivery or outcome verification.

The adapter expects a structured response containing a point and optionally a bounding rectangle, or a false found flag. For instance, a normalized center can be expressed as `{"x":500,"y":500,"space":"norm1000"}`. Evaluate a UI-specialized model such as UI-TARS only behind an adapter that returns the documented format. Compare it with a local-only baseline before selecting a deployment.

## Verification and diagnostics

A button event confirms dispatch only. Verification checks selected tabs, focus, checked or expanded state, a new tab title, localized retry progress or the configured verifier. Missing evidence leaves an uncertain outcome. Avoid repeating a partially delivered action.

In Debug, capture the turn and select its Targeting, Validation, Pointer, Input dispatch, Verification, Outcome and Stale rows. Copy the selection as Markdown. Look for the first failed stage, requested versus observed physical pixels, and whether both mouse events were delivered. Image and audio payloads are excluded from the text export. Review visible labels and transcripts before sharing.

## Regression procedure

Use the resolver, platform, interactive performance, control, model, routing and verification suites with the suite feature enabled. The resolver fixtures include the 353-pixel displacement, preview center, missing IDs, ultrawide monitor, two offset windows, negative origins, scaling, ambiguity and remote consent. The native control round trip creates its own disposable window and requires an interactive desktop.

For each real provider and layout, measure cold and warm UI Automation, OCR and grounding latency separately. Record verified correct actions, unresolved requests, prevented unsafe inputs and incorrect dispatches separately. Compare warm cache, UI Automation, OCR and visual medians with 50, 300, 750 and 2500 ms respectively. Require zero incorrect dispatches in deterministic fixtures. Synthetic results do not measure live provider accuracy.
