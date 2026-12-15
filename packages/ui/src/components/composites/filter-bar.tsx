import * as React from 'react';
import { cn } from '../../lib/utils';
import { Button } from '../ui/button';

export interface FilterBarProps extends Omit<React.ComponentProps<'div'>, 'aria-label'> {
  /** Accessible name of the filter group. */
  label: string;
  /** Number of active filters; shows the reset button when > 0. */
  activeCount?: number;
  resetLabel: string;
  onReset?: () => void;
  /** Text announced politely when the number of active filters changes (e.g. "2 filters active"). */
  activeSummary?: string;
}

/** Layout container for filter controls (the caller supplies the controls as children). */
export function FilterBar({
  label,
  activeCount = 0,
  resetLabel,
  onReset,
  activeSummary,
  className,
  children,
  ...props
}: FilterBarProps) {
  return (
    <div
      role="group"
      aria-label={label}
      data-slot="filter-bar"
      className={cn('flex flex-wrap items-center gap-2', className)}
      {...props}
    >
      {children}
      {activeCount > 0 && onReset ? (
        <Button variant="ghost" size="sm" onClick={onReset}>
          {resetLabel}
        </Button>
      ) : null}
      <span className="sr-only" role="status" aria-live="polite">
        {activeSummary ?? ''}
      </span>
    </div>
  );
}
