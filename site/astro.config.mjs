// @ts-check
import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";

// GitHub Pages serves the site at https://francisreboucas.github.io/structurecraft/.
export default defineConfig({
  site: "https://francisreboucas.github.io",
  base: "/structurecraft",
  trailingSlash: "always",
  // Addresses of the old landing pages and mdBook books still lead somewhere.
  redirects: {
    "/docs/en": "/structurecraft/docs/",
    "/docs/pt-BR": "/structurecraft/pt-br/docs/",
  },
  integrations: [
    starlight({
      title: "StructureCraft",
      description:
        "Open-source BIM modeling, structural analysis and design (steel and concrete) in Rust: a desktop app, a CLI and an MCP server for AI agents on the same core.",
      logo: { src: "./src/assets/icon.png", alt: "" },
      favicon: "/icon.png",
      defaultLocale: "root",
      locales: {
        root: { label: "English", lang: "en" },
        "pt-br": { label: "Português (Brasil)", lang: "pt-BR" },
      },
      social: [
        { icon: "github", label: "GitHub", href: "https://github.com/francisreboucas/structurecraft" },
      ],
      editLink: { baseUrl: "https://github.com/francisreboucas/structurecraft/edit/main/site/" },
      customCss: ["./src/styles/custom.css"],
      components: { Hero: "./src/components/Hero.astro" },
      sidebar: [
        {
          label: "User guide",
          translations: { "pt-BR": "Guia do usuário" },
          items: [
            "docs",
            "docs/download",
            "docs/getting-started",
            "docs/desktop-app",
            "docs/cli",
            "docs/workspaces",
            "docs/mcp",
            "docs/project-files",
          ],
        },
        {
          label: "Reference",
          translations: { "pt-BR": "Referência" },
          items: [
            { slug: "docs/ref/architecture", label: "Architecture", translations: { "pt-BR": "Arquitetura" } },
            {
              label: "RFCs",
              collapsed: true,
              items: ["docs/rfcs", { autogenerate: { directory: "docs/ref/rfcs" } }],
            },
            "docs/ref/contributing",
            "docs/ref/changelog",
          ],
        },
      ],
    }),
  ],
});
