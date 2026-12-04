# Third-party brand logos

Official logos of the services, providers and tools Prime Agent Desktop shows, in their owners'
own colours. Embedded and served by `src/brands.rs` as `brands/<file>.svg`.

**Rule for this app:** wherever a third-party brand appears (model providers, services, MCP
servers, plugins, IDEs) use the brand's original full-colour logo from this folder. No monograms,
no tinted glyphs. Brands whose official mark is single-colour ship their official
light-on-dark (`-on-dark`) and dark-on-light (`-on-light`) variants and the theme picks one.

## Trademarks

Every logo here is a trademark of its owner and is used only to identify that owner's product or
service (nominative use: "this row connects to OpenAI"). Prime Agent Desktop is not affiliated with,
sponsored or endorsed by any of them. The logos are **not** covered by this repository's licence;
follow each owner's brand guidelines (linked below) when reusing them. Do not recolour, distort,
crop, animate or combine them with other marks.

## Files

| File | Brand | Source (official) | Colour |
|---|---|---|---|
| `subq.svg` | SubQ (Subquadratic) symbol | [subq.ai](https://subq.ai/) home page, static symbol (`svg.bench-tbl__sym`); same layout as [subq.ai/images/introducing-subq.svg](https://subq.ai/images/introducing-subq.svg). No public brand kit found. | Full colour: `#fee235` `#888888` `#2f499e` `#3f7d3c` `#ea5324` |
| `prime-intellect-on-dark.svg` / `-on-light.svg` | Prime Intellect butterfly (used for Prime Inference) | Symbol (first two paths, the butterfly) of [primeintellect.ai/backgrounds/refactor/logo.svg](https://www.primeintellect.ai/backgrounds/refactor/logo.svg), the site's header lockup. No public brand kit found. | Monochrome by design: white on dark (as on the site), black on light |
| `openai-on-dark.svg` / `-on-light.svg` | OpenAI Blossom | [openai.com/brand](https://openai.com/brand/) → [cdn.openai.com/brand/openai-logos.zip](https://cdn.openai.com/brand/openai-logos.zip) (`OAI_OpenAI-Blossom_White.svg`, `_Black.svg`) | Monochrome by design: white / black |
| `anthropic-on-dark.svg` / `-on-light.svg` | Anthropic symbol (A\\) | [anthropic.com/press-kit](https://www.anthropic.com/press-kit) (press kit zip → `Anthropic logos/2 Anthropic symbol/SVG/Anthropic symbol - Ivory.svg`, `- Slate.svg`) | Official Ivory `#FAF9F5` / Slate `#141413` |
| `openrouter-on-dark.svg` / `-on-light.svg` | OpenRouter glyph | [openrouter.ai/brand/v2/openrouter-glyph-dark.svg](https://openrouter.ai/brand/v2/openrouter-glyph-dark.svg) and [`-glyph-light.svg`](https://openrouter.ai/brand/v2/openrouter-glyph-light.svg) (linked from openrouter.ai) | Official lime `#C8FF00` on dark, violet `#7624F4` on light |
| `vscode.svg` | Visual Studio Code icon | [code.visualstudio.com/brand](https://code.visualstudio.com/brand) → [visual-studio-code-icons.zip](https://code.visualstudio.com/assets/branding/visual-studio-code-icons.zip) (`vscode.svg`) | Full colour (blues, gradient sheen) |
| `github-on-dark.svg` / `-on-light.svg` | GitHub Invertocat | [github.com/logos](https://github.com/logos) → [brand.github.com/GitHub_Logos.zip](https://brand.github.com/GitHub_Logos.zip) (`GitHub_Invertocat_White.svg`, `_Black.svg`) | Monochrome by design: white / black |
| `mcp-on-dark.svg` / `-on-light.svg` | Model Context Protocol mark | [modelcontextprotocol.io](https://modelcontextprotocol.io/) site logo (`logo/dark.svg`, `logo/light.svg` on mintcdn.com/mcp), mark only (the three stroked paths of the lockup) | Monochrome by design: white / black |
| `custom-endpoint.svg` | *Not a brand.* Neutral glyph for "Custom OpenAI-compatible" endpoints | Hugeicons free Plug01Icon (MIT, as `assets/icons/plug.svg`) | Tinted with the text colour |

`subq.svg`, `prime-intellect-*` and the MCP files are taken from the brands' own websites because
no press or brand kit was found for them (checked 2026-12-04: subq.ai links none and
subquadratic.com did not answer; primeintellect.ai `/brand`, `/press`, `/press-kit` are 404; the
MCP logo is the one modelcontextprotocol.io itself serves). Replace them with brand-kit files if
the owners publish one.

## What was changed from the originals

Shapes and colours are untouched. Only the wrapper changed so GPUI's resvg renders them the
same everywhere:

- Each file's viewBox is a **square** fitted to the mark (centred, the SubQ symbol keeps 6 %
  breathing room), and the root declares `width="32" height="32"`. `src/brands.rs` rewrites that
  size per call site (`brands/<file>.svg@<px>`) so `img()` rasterises at exactly 2x the drawn size.
- CSS classes became `fill` attributes (OpenRouter), single-colour fills were written out
  explicitly, and GitHub's no-op `clipPath` wrapper was dropped.
- Lockups were cut to the symbol (Prime Intellect, MCP).
- `vscode.svg`: the two `feGaussianBlur` drop-shadow filters were removed (GPUI's resvg is built
  without filter support, so they would not draw anyway); the mask, gradient and overlay blend
  are kept.

No file contains filters, CSS, scripts, text or embedded rasters (enforced by
`brands::tests::every_brand_has_files_for_both_themes_that_load`).

## Sizes in the app

- Settings › Providers rows: 20 px, centred in the row's neutral 36 px well (a plain surface with
  clear space, never a coloured badge behind the mark).
- Composer model menu: 14 px beside each provider group header and model row, no tile.
