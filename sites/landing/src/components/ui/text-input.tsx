import { type InputHTMLAttributes, useId } from "react";

interface TextInputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, "id"> {
  /** Uppercase label above the input. */
  label: string;
  /** Input name attribute. */
  name: string;
  /** Error message. Renders red border and message below input. */
  error?: string;
}

/**
 * Styled text input with uppercase label, dimension-line focus indicator,
 * and error state.
 */
export function TextInput({ label, name, error, className, disabled, ...props }: TextInputProps) {
  const id = useId();
  const hasError = !!error;

  return (
    <div className={className}>
      <label
        htmlFor={id}
        className={[
          "block font-display text-[12px] font-bold uppercase tracking-button mb-1.5",
          hasError ? "text-error" : "text-neutral-600",
          "peer-focus:text-teal-primary",
        ].join(" ")}
      >
        {label}
      </label>
      <div className="flex">
        <input
          id={id}
          name={name}
          disabled={disabled}
          className={[
            "w-full px-3 py-2.5 font-body text-body text-neutral-950 rounded-sharp outline-none transition-colors",
            "border-2",
            hasError
              ? "border-error"
              : "border-neutral-200 focus:border-teal-primary",
            "focus:shadow-[inset_3px_0_0_0_#1A7A7A]",
            disabled ? "opacity-50 cursor-not-allowed" : "",
          ].join(" ")}
          aria-invalid={hasError || undefined}
          aria-describedby={hasError ? `${id}-error` : undefined}
          {...props}
        />
      </div>
      {hasError && (
        <p id={`${id}-error`} className="mt-1 text-[13px] text-error">
          {error}
        </p>
      )}
    </div>
  );
}
