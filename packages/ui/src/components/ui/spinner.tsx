// Provenance: shadcn/ui "base-vega" style (Base UI variant), component "spinner".
// Upstream: https://ui.shadcn.com/r/styles/base-vega/spinner.json (https://github.com/shadcn-ui/ui), MIT licence, Copyright (c) 2023 shadcn (full text in packages/config/THIRD-PARTY.md).
// Fetched 2026-12-15 from the official registry; adapted only to this package's layout (import paths for
// `cn` and sibling components, lucide-react icon instead of the registry icon placeholder, no "use client",
// formatted with the workspace prettier config; the built-in English "Loading" label is replaced by a required aria-label prop so the application supplies translations).
import { cn } from '../../lib/utils';

import { Loader2Icon } from 'lucide-react';

function Spinner({ className, ...props }: React.ComponentProps<'svg'> & { 'aria-label': string }) {
  return (
    <Loader2Icon
      data-slot="spinner"
      role="status"
      className={cn('size-4 animate-spin', className)}
      {...props}
    />
  );
}

export { Spinner };
