# StructureCraft site

The landing page and documentation at <https://francisreboucas.github.io/structurecraft/>,
built with [Astro Starlight](https://starlight.astro.build/). Needs Node 22 or later.

```bash
cd site
npm ci
npm run dev      # http://localhost:4321/structurecraft/
npm run build    # writes dist/
```

- `src/content/docs/` holds the pages: the landing page (`index.mdx`) and the user guide
  (`docs/`) in English, and their Portuguese versions under `pt-br/`.
- `scripts/sync-docs.mjs` runs before `dev` and `build`: it copies `docs/ARCHITECTURE.md`,
  `docs/rfcs/`, `CONTRIBUTING.md` and `CHANGELOG.md` from the repository into
  `src/content/docs/docs/ref/` (not committed). Edit those files where they are.
- The landing page's text is in `src/components/strings.ts`, its layout in `Hero.astro` and
  `Landing.astro`, the theme in `src/styles/custom.css`. Screenshots live in `public/screenshots/`.
- The `Site` workflow builds it on pull requests and deploys it on pushes to `main`.
