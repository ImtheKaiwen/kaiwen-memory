// Provenance: shadcn/ui "base-vega" style (Base UI variant), component "aspect-ratio".
// Upstream: https://ui.shadcn.com/r/styles/base-vega/aspect-ratio.json (https://github.com/shadcn-ui/ui), MIT licence, Copyright (c) 2023 shadcn (full text in packages/config/THIRD-PARTY.md).
// Retrieved 2026-12-16 from the official registry; adapted only to this package's layout (import paths for `cn`, sibling components and hooks,
// lucide-react icons instead of the registry icon placeholder, no "use client", formatted with the workspace prettier config).
import { cn } from '../../lib/utils';

function AspectRatio({
  ratio,
  className,
  ...props
}: React.ComponentProps<'div'> & { ratio: number }) {
  return (
    <div
      data-slot="aspect-ratio"
      style={
        {
          '--ratio': ratio,
        } as React.CSSProperties
      }
      className={cn('relative aspect-(--ratio)', className)}
      {...props}
    />
  );
}

export { AspectRatio };
