import { type ButtonHTMLAttributes } from "react";

type ButtonVariant = "primary" | "secondary" | "ghost";
type ButtonSize = "sm" | "md" | "lg";

interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** Visual style variant. */
  variant?: ButtonVariant;
  /** Size preset. */
  size?: ButtonSize;
}

const baseStyles =
  "inline-flex items-center justify-center font-display font-bold uppercase tracking-button rounded-sharp border-2 transition-colors cursor-pointer disabled:opacity-60 disabled:cursor-not-allowed focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-teal-primary";

const variantStyles: Record<ButtonVariant, string> = {
  primary:
    "bg-teal-primary text-white border-teal-primary hover:bg-teal-dark hover:border-teal-dark",
  secondary:
    "bg-transparent text-teal-primary border-teal-primary hover:bg-teal-surface hover:text-teal-dark",
  ghost:
    "bg-transparent text-teal-primary border-transparent hover:underline hover:underline-offset-[3px]",
};

const sizeStyles: Record<ButtonSize, string> = {
  sm: "px-4 py-1.5 text-[12px]",
  md: "px-6 py-2.5 text-[14px]",
  lg: "px-8 py-3.5 text-[16px]",
};

/**
 * Button with three variants (primary, secondary, ghost) and three sizes.
 *
 * Sharp 1px border-radius, uppercase label, bold weight — consistent with
 * the soll brand's engineered, precise aesthetic.
 */
export function Button({
  variant = "primary",
  size = "md",
  className,
  ...props
}: ButtonProps) {
  return (
    <button
      className={[baseStyles, variantStyles[variant], sizeStyles[size], className]
        .filter(Boolean)
        .join(" ")}
      {...props}
    />
  );
}
