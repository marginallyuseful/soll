import type { Metadata } from "next";
import "./globals.css";

export const metadata: Metadata = {
  title: "soll — static import graph analyzer",
  description: "Scope developer workflows to only the files affected by a change.",
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en">
      <body>{children}</body>
    </html>
  );
}
