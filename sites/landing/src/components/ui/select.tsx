"use client";

import * as SelectPrimitive from "@radix-ui/react-select";
import { useId } from "react";

interface SelectOption {
  value: string;
  label: string;
}

interface SelectProps {
  /** Uppercase label above the select. */
  label: string;
  /** Form field name. */
  name: string;
  /** Available options. */
  options: SelectOption[];
  /** Placeholder text when nothing is selected. */
  placeholder?: string;
  /** Controlled value. */
  value?: string;
  /** Change handler. */
  onValueChange?: (value: string) => void;
  /** Disabled state. */
  disabled?: boolean;
  className?: string;
}

/**
 * Custom styled select using Radix UI Select primitive.
 * Sharp corners, teal focus state, uppercase label.
 */
export function Select({
  label,
  name,
  options,
  placeholder = "Select...",
  value,
  onValueChange,
  disabled,
  className,
}: SelectProps) {
  const id = useId();

  return (
    <div className={className}>
      <label
        htmlFor={id}
        className="block font-display text-[12px] font-bold uppercase tracking-button mb-1.5 text-neutral-600"
      >
        {label}
      </label>
      <SelectPrimitive.Root
        name={name}
        value={value}
        onValueChange={onValueChange}
        disabled={disabled}
      >
        <SelectPrimitive.Trigger
          id={id}
          className={[
            "w-full flex items-center justify-between px-3 py-2.5",
            "font-body text-body text-neutral-950",
            "border-2 border-neutral-200 rounded-sharp",
            "focus:border-teal-primary focus:outline-none",
            "data-[disabled]:opacity-50 data-[disabled]:cursor-not-allowed",
            "bg-white",
          ].join(" ")}
        >
          <SelectPrimitive.Value placeholder={placeholder} />
          <SelectPrimitive.Icon className="text-neutral-400 text-[12px]">
            ▼
          </SelectPrimitive.Icon>
        </SelectPrimitive.Trigger>

        <SelectPrimitive.Portal>
          <SelectPrimitive.Content
            className="bg-white border-2 border-neutral-200 rounded-sharp shadow-lg overflow-hidden"
            position="popper"
            sideOffset={4}
          >
            <SelectPrimitive.Viewport>
              {options.map((opt) => (
                <SelectPrimitive.Item
                  key={opt.value}
                  value={opt.value}
                  className={[
                    "px-3 py-2 font-body text-body text-neutral-950 cursor-pointer outline-none",
                    "data-[highlighted]:bg-teal-surface data-[highlighted]:text-teal-dark",
                  ].join(" ")}
                >
                  <SelectPrimitive.ItemText>{opt.label}</SelectPrimitive.ItemText>
                </SelectPrimitive.Item>
              ))}
            </SelectPrimitive.Viewport>
          </SelectPrimitive.Content>
        </SelectPrimitive.Portal>
      </SelectPrimitive.Root>
    </div>
  );
}
