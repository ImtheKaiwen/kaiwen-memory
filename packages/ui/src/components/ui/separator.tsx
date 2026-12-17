// Provenance: shadcn/ui "base-vega" style (Base UI variant), component "separator".
// Upstream: https://ui.shadcn.com/r/styles/base-vega/separator.json (https://github.com/shadcn-ui/ui), MIT licence, Copyright (c) 2023 shadcn (full text in packages/config/THIRD-PARTY.md).
// Fetched 2026-12-15 from the official registry; adapted only to this package's layout (import paths for
// `cn`, sibling components, lucide-react icons instead of the registry icon placeholder, no "use client", formatted with the workspace prettier config; user-facing
// default strings (close/previous/next labels) replaced by required props so the application supplies translations).
import { Separator as SeparatorPrimitive } from '@base-ui/react/separator';
import { cn } from '../../lib/utils';

function Separator({ className, orientation = 'horizontal', ...props }: SeparatorPrimitive.Props) {
  return (
    <SeparatorPrimitive
      data-slot="separator"
      orientation={orientation}
      className={cn(
        'shrink-0 bg-border data-horizontal:h-px data-horizontal:w-full data-vertical:w-px data-vertical:self-stretch',
        className,
      )}
      {...props}
    />
  );
}

export { Separator };
