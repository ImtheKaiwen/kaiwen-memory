import { useVirtualizer } from '@tanstack/react-virtual';
import * as React from 'react';
import { cn } from '../../lib/utils';

export interface VirtualListProps extends Omit<
  React.ComponentProps<'div'>,
  'children' | 'aria-label'
> {
  /** Accessible name of the list (translated by the caller). */
  label: string;
  count: number;
  /** Fixed or estimated row height in px. */
  estimateSize: number;
  /** Height of the scroll viewport in px. */
  height: number;
  renderItem: (index: number) => React.ReactNode;
  overscan?: number;
}

/**
 * Windowed list for 10 000+ rows: only the visible rows are in the DOM. The scroll container is focusable so
 * it can be scrolled with the keyboard; rows expose their position (aria-posinset / aria-setsize).
 */
export function VirtualList({
  label,
  count,
  estimateSize,
  height,
  renderItem,
  overscan = 8,
  className,
  style,
  ...props
}: VirtualListProps) {
  const parentRef = React.useRef<HTMLDivElement>(null);
  // eslint-disable-next-line react-hooks/incompatible-library -- TanStack hooks are fine without the React Compiler (not used)
  const virtualizer = useVirtualizer({
    count,
    getScrollElement: () => parentRef.current,
    estimateSize: () => estimateSize,
    overscan,
    initialRect: { width: 0, height },
  });
  return (
    <div
      ref={parentRef}
      tabIndex={0}
      data-slot="virtual-list"
      className={cn(
        'overflow-auto rounded-lg border focus-visible:ring-3 focus-visible:ring-ring/50',
        className,
      )}
      style={{ height, ...style }}
      {...props}
    >
      <div
        role="list"
        aria-label={label}
        style={{ height: virtualizer.getTotalSize(), position: 'relative', width: '100%' }}
      >
        {virtualizer.getVirtualItems().map((item) => (
          <div
            key={item.key}
            role="listitem"
            aria-posinset={item.index + 1}
            aria-setsize={count}
            style={{
              position: 'absolute',
              top: 0,
              left: 0,
              width: '100%',
              height: item.size,
              transform: `translateY(${item.start}px)`,
            }}
          >
            {renderItem(item.index)}
          </div>
        ))}
      </div>
    </div>
  );
}
