import type { Config } from "tailwindcss";

const config: Config = {
  content: [
    "./src/**/*.{ts,tsx}",
    "./content/**/*.mdx",
  ],
  theme: {
    extend: {
      colors: {
        teal: {
          primary: "#1A7A7A",
          light: "#2DA0A0",
          dark: "#0E5555",
          surface: "#E5F3F3",
        },
        neutral: {
          50: "#F5F5F5",
          200: "#E5E5E5",
          400: "#999999",
          600: "#666666",
          800: "#333333",
          950: "#111111",
        },
        error: "#DC2626",
        success: "#16A34A",
        warning: "#CA8A04",
        info: "#2563EB",
      },
      fontFamily: {
        display: ["var(--font-inter)", "Inter", "sans-serif"],
        body: ["var(--font-inter)", "Inter", "sans-serif"],
        mono: ["var(--font-jetbrains-mono)", "JetBrains Mono", "Fira Code", "monospace"],
      },
      maxWidth: {
        narrow: "680px",
        default: "1080px",
        wide: "1280px",
      },
      letterSpacing: {
        display: "2.5px",
        h1: "2px",
        h2: "1.5px",
        h3: "1px",
        h4: "0.5px",
        button: "1px",
      },
      fontSize: {
        display: ["48px", { lineHeight: "1.1", fontWeight: "700" }],
        h1: ["36px", { lineHeight: "1.2", fontWeight: "700" }],
        h2: ["28px", { lineHeight: "1.3", fontWeight: "700" }],
        h3: ["22px", { lineHeight: "1.4", fontWeight: "700" }],
        h4: ["18px", { lineHeight: "1.4", fontWeight: "700" }],
        body: ["16px", { lineHeight: "1.6", fontWeight: "400" }],
        small: ["14px", { lineHeight: "1.5", fontWeight: "400" }],
        code: ["14px", { lineHeight: "1.6", fontWeight: "400" }],
      },
      borderRadius: {
        sharp: "1px",
      },
    },
  },
  plugins: [],
};

export default config;
