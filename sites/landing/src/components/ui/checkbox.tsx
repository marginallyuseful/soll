"use client";

import * as CheckboxPrimitive from "@radix-ui/react-checkbox";
import { useId } from "react";

interface CheckboxProps {
  /** Label text next to the checkbox. */
  label: string;
  /** Form field name. */
  name: string;
  /** Controlled checked state. */
  checked?: boolean;
  /** Change handler. */
  onCheckedChange?: (checked: boolean) => void;
  /** Disabled state. */
  disabled?: boolean;
  className?: string;
}

/**
 * Custom styled checkbox using Radix UI Checkbox primitive.
 * Teal fill when checked, sharp corners, checkmark indicator.
 */
export function Checkbox({
  label,
  name,
  checked,
  onCheckedChange,
  disabled,
  className,
}: CheckboxProps) {
  const id = useId();

  return (
    <div className={["flex items-center gap-2", className].filter(Boolean).join(" ")}>
      <CheckboxPrimitive.Root
        id={id}
        name={name}
        checked={checked}
        onCheckedChange={onCheckedChange}
        disabled={disabled}
        className={[
          "w-[18px] h-[18px] border-2 rounded-sharp flex items-center justify-center",
          "border-teal-primary",
          "data-[state=checked]:bg-teal-primary",
          "data-[disabled]:opacity-50 data-[disabled]:cursor-not-allowed",
          "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-teal-primary",
        ].join(" ")}
      >
        <CheckboxPrimitive.Indicator>
          <svg width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
            <path
              d="M2 6L5 9L10 3"
              stroke="white"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
        </CheckboxPrimitive.Indicator>
      </CheckboxPrimitive.Root>
      <label
        htmlFor={id}
        className="font-body text-body text-neutral-950 select-none cursor-pointer"
      >
        {label}
      </label>
    </div>
  );
}
