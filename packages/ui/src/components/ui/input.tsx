// Provenance: shadcn/ui "base-vega" style (Base UI variant), component "input".
// Upstream: https://ui.shadcn.com/r/styles/base-vega/input.json (https://github.com/shadcn-ui/ui), MIT licence, Copyright (c) 2023 shadcn (full text in packages/config/THIRD-PARTY.md).
// Fetched 2026-12-15 from the official registry; adapted only to this package's layout (import paths for
// `cn`, sibling components, lucide-react icons instead of the registry icon placeholder, no "use client", formatted with the workspace prettier config; user-facing
// default strings (close/previous/next labels) replaced by required props so the application supplies translations).
import * as React from 'react';
import { Input as InputPrimitive } from '@base-ui/react/input';
import { cn } from '../../lib/utils';

function Input({ className, type, ...props }: React.ComponentProps<'input'>) {
  return (
    <InputPrimitive
      type={type}
      data-slot="input"
      className={cn(
        'h-9 w-full min-w-0 rounded-md border border-input bg-transparent px-2.5 py-1 text-base shadow-xs transition-[color,box-shadow] outline-none file:inline-flex file:h-7 file:border-0 file:bg-transparent file:text-sm file:font-medium file:text-foreground placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 md:text-sm dark:bg-input/30 dark:aria-invalid:border-destructive/50 dark:aria-invalid:ring-destructive/40',
        className,
      )}
      {...props}
    />
  );
}

export { Input };
