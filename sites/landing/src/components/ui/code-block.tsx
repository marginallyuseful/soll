"use client";

import { useEffect, useState, useCallback } from "react";
import { type BundledLanguage, codeToHtml } from "shiki";
import { sollTealTheme } from "@/lib/shiki-theme";

interface CodeBlockProps {
  /** Raw code string. */
  code: string;
  /** Language for syntax highlighting. */
  language: BundledLanguage;
  /** Optional filename shown in tab header. */
  filename?: string;
  className?: string;
}

/**
 * Syntax-highlighted code block using Shiki with the custom soll-teal theme.
 *
 * Shows a filename tab (with dimension-line accent), line numbers in muted teal,
 * and a copy button. Dark teal-tinted background.
 */
export function CodeBlock({ code, language, filename, className }: CodeBlockProps) {
  const [html, setHtml] = useState<string>("");
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    codeToHtml(code, {
      lang: language,
      theme: sollTealTheme,
    }).then(setHtml);
  }, [code, language]);

  const handleCopy = useCallback(async () => {
    await navigator.clipboard.writeText(code);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  }, [code]);

  return (
    <div className={["rounded-sharp overflow-hidden", className].filter(Boolean).join(" ")}>
      {/* Header */}
      <div className="flex justify-between items-center px-4 py-2 bg-[#0E1B1B] border-b border-[#1A3333]">
        {filename && (
          <div className="flex items-center gap-1.5">
            <div className="w-px h-2.5 bg-teal-light" />
            <div className="h-px w-2 bg-teal-light" />
            <span className="font-mono text-[12px] text-[#7DD3D3]">{filename}</span>
          </div>
        )}
        {!filename && <div />}
        <button
          onClick={handleCopy}
          className="font-mono text-[11px] text-[#4A6B6B] hover:text-teal-light transition-colors cursor-pointer"
          aria-label="Copy code"
        >
          {copied ? "COPIED" : "COPY"}
        </button>
      </div>

      {/* Code */}
      <div
        role="code"
        className="p-4 bg-[#0E1B1B] overflow-x-auto [&_pre]:!bg-transparent [&_code]:!bg-transparent [&_code]:font-mono [&_code]:text-code"
        dangerouslySetInnerHTML={{ __html: html }}
      />
    </div>
  );
}
