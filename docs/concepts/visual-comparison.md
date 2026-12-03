# Prime Agent Desktop visual comparison

This revision uses Prime Agent’s own visual identity and the MiniMax recording’s desktop interactions. The concepts explore macOS-style curvature for a Windows desktop application.

| Element | Prime Intellect and Prime Agent | MiniMax recording | Revised desktop concept |
| --- | --- | --- | --- |
| Identity | The official GitHub avatar uses a white organic mark. The terminal splash and current Rust TUI preview show the same silhouette as a pixel mark. | The recording uses MiniMax’s own blue identity and status treatment. | Reference the white Prime mark in the workspace and agent attribution. |
| Color | The published splash has a black canvas. The Rust TUI preview uses a near-black background, light monospaced text, and muted separators. | The dark recording samples around #171717 to #262626 across sidebar, workspace, and composer, with some blue UI accents. | Use neutral black and gray surfaces, silver labels, and white controls. The first pass introduced seafoam without a source for it. |
| Shape | The terminal presents a flat canvas and compact rows. | Around 0:34–0:36 and 1:45–1:46, the dark workspace shows softly rounded surfaces, a curved composer, and an anchored popover. | Use visible outer window curvature, a recessed composer, and softly rounded selected rows. Keep the nav and workspace seams fine. |
| Density and behavior | The Rust preview puts engine, model, and working directory close to one another and keeps interaction compact. | The fixed composer tracks the pane width, activity collapses into rows, and a review area can coexist with the conversation. | Keep model selection and repository context visible, preserve composer placement, and keep the review pane secondary. |

## References

- [Prime Intellect GitHub identity](https://github.com/PrimeIntellect-ai)
- [Prime Agent launch, including the official splash](https://www.primeintellect.ai/blog/prime-agent)
- [Rust rewrite, including the side-by-side TUI preview](https://www.primeintellect.ai/blog/prime-agent-rust)
- [MiniMax recording analysis](../minimax-reference.md)

## Revised images

- [New session](new-session-v2.png)
- [Live run and changes](live-run-v2.png)

These are generated design concepts. The live-run image contains an illustrative percentage. Product progress depends on values the integration can verify.

## Image generation prompts

Generated with the built-in image generation tool. Inputs were the Prime Intellect GitHub avatar and a frame from the official splash.

### New session

~~~text
Use case: ui-mockup. High-fidelity design concept for Prime Agent Desktop, a Rust GPUI coding app. Input image 1 is the official Prime Intellect white organic mark on black, used only as the small engine identifier. Input 2 is the official agent splash still, a palette and tone reference. Design an original desktop interface, not a clone of either reference. Landscape 16:10, a single straight-on app window with 26px visibly curved corners inset ~32px on a neutral #222222 background so its silhouette is unmistakable. Refined macOS-inspired curves and inset composer, Windows-compatible understated top-right controls. Neutral near-black entire work canvas #080808, rail #101010, elevated input #151515, thin neutral seams #282828; chrome, UI and logo strictly grayscale with white actions and silver text. Absolutely no green, teal, blue, magenta, gradient, glow, textured backdrop, decorative dashboard cards or fake claim of official endorsement. Use the supplied Prime mark, not slashes, letters or a fabricated monogram. Careful alignment and very crisp neutral typography. Compact real product density. Sidebar about 16% width with a small white Prime engine mark above “atlas”, “New session”, “Sessions”, “Fix cache invalidation”, “Review storage tests”, and a small Settings icon at the bottom. Use fine neutral outline icons, active row lightened subtly in grayscale. Use consistent centered transcript geometry with a measured readable width, a rounded 18px composer and the control order attach, “SubQ Savant”, action aligned right. Restrained monospace repo and tool metadata. Never flood the full width with oversized body text. State: new session. Keep the right pane closed. Center a compact form in the workspace slightly above the midpoint. Above it use the referenced white Prime mark at a modest 54px displayed alone, one small centered title "Prime Agent", and discreet workspace context "atlas / main". The two-line-capable composer has a quiet, continuous curved outline, placeholder "Ask Prime to work on atlas", a plus attach icon and “SubQ Savant” at lower left, and a circular silver send arrow at lower right. Below are two small plain shortcut rows "Inspect repository" and "Run tests". Keep most of the canvas quiet and empty. No invented slogan.
~~~

### Live run and changes

~~~text
Use case: ui-mockup. High-fidelity design concept for Prime Agent Desktop, a Rust GPUI coding app. Input image 1 is the official Prime Intellect white organic mark on black, used only as the small engine identifier. Input 2 is the official agent splash still, a palette and tone reference. Design an original desktop interface, not a clone of either reference. Landscape 16:10, a single straight-on app window with 26px visibly curved corners inset ~32px on a neutral #222222 background so its silhouette is unmistakable. Refined macOS-inspired curves and inset composer, Windows-compatible understated top-right controls. Neutral near-black entire work canvas #080808, rail #101010, elevated input #151515, thin neutral seams #282828; chrome, UI and logo strictly grayscale with white actions and silver text. Absolutely no green, teal, blue, magenta, gradient, glow, textured backdrop, decorative dashboard cards or fake claim of official endorsement. Use the supplied Prime mark, not slashes, letters or a fabricated monogram. Careful alignment and very crisp neutral typography. Compact real product density. Sidebar about 16% width with a small white Prime engine mark above “atlas”, “New session”, “Sessions”, “Fix cache invalidation”, “Review storage tests”, and a small Settings icon at the bottom. Use fine neutral outline icons, active row lightened subtly in grayscale. Use consistent centered transcript geometry with a measured readable width, a rounded 18px composer and the control order attach, “SubQ Savant”, action aligned right. Restrained monospace repo and tool metadata. Never flood the full width with oversized body text. State: a live run with review pane open. Use real relative UI proportions: left rail 16%, conversation ~55%, and right detail pane ~29% with a delicate separator and slightly inset rounded top edge. The selected session is “Fix cache invalidation”. A small header reads “Fix cache invalidation” and muted “atlas / main”. Show one user turn “Fix stale reads after a cache update.” and one assistant line “I found where the old entry survives a write.” with a small white Prime mark at the gutter. Under it, two compact flush rows “Read src/cache.rs” with check icon and “Run cargo test cache” with a small silver progress ring, followed by the streaming text “Checking the regression test” and a pale insertion bar. Keep the rounded composer anchored to the bottom of the conversation pane with compact plus attach icon, “SubQ Savant” label and circular square-stop button on the far right. Right detail pane header “Changes”, then "src/cache.rs" and "tests/cache.rs", then a concise monospace Rust diff with literal "- return result;" and "+ cache.invalidate(key);" using pale plus/minus marks and neutral values, strictly grayscale. Realistic native app density and calm whitespace.
~~~
