interface FooterLink {
  label: string;
  href: string;
}

interface FooterColumn {
  title: string;
  links: FooterLink[];
}

interface FooterProps {
  /** Navigation columns displayed in the footer. */
  columns: FooterColumn[];
  className?: string;
}

/**
 * Dark footer with dimension-line separator, soll lockup, nav columns,
 * and marginallyuseful copyright.
 */
export function Footer({ columns, className }: FooterProps) {
  const year = new Date().getFullYear();

  return (
    <footer className={["bg-neutral-950", className].filter(Boolean).join(" ")}>
      {/* Dimension-line separator */}
      <div className="px-12">
        <svg width="100%" height="10" className="block" aria-hidden="true">
          <line x1="0" y1="1" x2="0" y2="9" stroke="#1A7A7A" strokeWidth="1" />
          <line x1="0" y1="5" x2="100%" y2="5" stroke="#1A7A7A" strokeWidth="1" />
          <line x1="100%" y1="1" x2="100%" y2="9" stroke="#1A7A7A" strokeWidth="1" />
        </svg>
      </div>

      <div className="px-12 py-12 flex justify-between items-start">
        {/* Lockup */}
        <div>
          <div className="font-display text-[20px] font-bold tracking-display uppercase text-teal-light">
            ◺ SOLL
          </div>
          <p className="font-body text-small text-neutral-600 mt-2">
            Static import graph analyzer
          </p>
        </div>

        {/* Nav columns */}
        <div className="flex gap-12">
          {columns.map((col) => (
            <div key={col.title}>
              <div className="font-display text-[12px] font-bold uppercase tracking-button text-neutral-600 mb-3">
                {col.title}
              </div>
              <div className="flex flex-col gap-2">
                {col.links.map((link) => (
                  <a
                    key={link.href}
                    href={link.href}
                    className="font-body text-small text-neutral-400 hover:text-teal-light no-underline hover:no-underline transition-colors"
                  >
                    {link.label}
                  </a>
                ))}
              </div>
            </div>
          ))}
        </div>
      </div>

      {/* Copyright */}
      <div className="px-12 pb-6 text-center">
        <span className="font-body text-[12px] text-[#4A4A4A]">
          © {year} marginallyuseful
        </span>
      </div>
    </footer>
  );
}
