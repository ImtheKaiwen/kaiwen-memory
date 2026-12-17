// Provenance: shadcn/ui "base-vega" style (Base UI variant), component "skeleton".
// Upstream: https://ui.shadcn.com/r/styles/base-vega/skeleton.json (https://github.com/shadcn-ui/ui), MIT licence, Copyright (c) 2023 shadcn (full text in packages/config/THIRD-PARTY.md).
// Fetched 2026-12-15 from the official registry; adapted only to this package's layout (import paths for
// `cn`, sibling components, lucide-react icons instead of the registry icon placeholder, no "use client", formatted with the workspace prettier config; user-facing
// default strings (close/previous/next labels) replaced by required props so the application supplies translations).
import { cn } from '../../lib/utils';

function Skeleton({ className, ...props }: React.ComponentProps<'div'>) {
  return (
    <div
      data-slot="skeleton"
      className={cn('animate-pulse rounded-md bg-muted', className)}
      {...props}
    />
  );
}

export { Skeleton };
