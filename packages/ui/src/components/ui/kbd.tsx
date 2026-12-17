// Provenance: shadcn/ui "base-vega" style (Base UI variant), component "kbd".
// Upstream: https://ui.shadcn.com/r/styles/base-vega/kbd.json (https://github.com/shadcn-ui/ui), MIT licence, Copyright (c) 2023 shadcn (full text in packages/config/THIRD-PARTY.md).
// Fetched 2026-12-15 from the official registry; adapted only to this package's layout (import paths for
// `cn` and sibling components, lucide-react icon instead of the registry icon placeholder, no "use client",
// formatted with the workspace prettier config).
import { cn } from '../../lib/utils';

function Kbd({ className, ...props }: React.ComponentProps<'kbd'>) {
  return (
    <kbd
      data-slot="kbd"
      className={cn(
        "pointer-events-none inline-flex h-5 w-fit min-w-5 items-center justify-center gap-1 rounded-sm bg-muted px-1 font-sans text-xs font-medium text-muted-foreground select-none in-data-[slot=tooltip-content]:bg-background/20 in-data-[slot=tooltip-content]:text-background dark:in-data-[slot=tooltip-content]:bg-background/10 [&_svg:not([class*='size-'])]:size-3",
        className,
      )}
      {...props}
    />
  );
}

function KbdGroup({ className, ...props }: React.ComponentProps<'div'>) {
  return (
    <kbd
      data-slot="kbd-group"
      className={cn('inline-flex items-center gap-1', className)}
      {...props}
    />
  );
}

export { Kbd, KbdGroup };
