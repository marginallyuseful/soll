import type { ThemeRegistrationRaw } from "shiki";

/** Monochromatic teal syntax theme for soll code blocks. */
const tokenRules = [
  { scope: "keyword", settings: { foreground: "#2DA0A0" } },
  {
    scope: ["keyword.control", "keyword.operator.expression", "storage.type", "storage.modifier"],
    settings: { foreground: "#2DA0A0" },
  },
  { scope: "string", settings: { foreground: "#4DC9C9" } },
  { scope: ["string.quoted", "string.template"], settings: { foreground: "#4DC9C9" } },
  { scope: "comment", settings: { foreground: "#4A6B6B", fontStyle: "italic" } },
  {
    scope: ["comment.line", "comment.block"],
    settings: { foreground: "#4A6B6B", fontStyle: "italic" },
  },
  { scope: "entity.name.function", settings: { foreground: "#E5F3F3", fontStyle: "bold" } },
  {
    scope: ["entity.name.type", "entity.name.class", "support.type"],
    settings: { foreground: "#7DD3D3" },
  },
  { scope: "constant.numeric", settings: { foreground: "#99E0E0" } },
  { scope: ["constant.language", "constant.other"], settings: { foreground: "#99E0E0" } },
  { scope: "punctuation", settings: { foreground: "#6B9999" } },
  {
    scope: ["punctuation.definition", "punctuation.separator", "meta.brace"],
    settings: { foreground: "#6B9999" },
  },
  {
    scope: ["keyword.operator", "keyword.operator.assignment"],
    settings: { foreground: "#6B9999" },
  },
  { scope: "variable", settings: { foreground: "#E5F3F3" } },
  { scope: ["variable.parameter", "variable.other"], settings: { foreground: "#E5F3F3" } },
  { scope: ["entity.name.tag", "support.class.component"], settings: { foreground: "#2DA0A0" } },
  { scope: ["entity.other.attribute-name"], settings: { foreground: "#7DD3D3" } },
];

export const sollTealTheme: ThemeRegistrationRaw = {
  name: "soll-teal",
  type: "dark",
  colors: {
    "editor.background": "#0E1B1B",
    "editor.foreground": "#E5F3F3",
  },
  settings: [{ settings: { foreground: "#E5F3F3", background: "#0E1B1B" } }, ...tokenRules],
  tokenColors: [...tokenRules],
};
