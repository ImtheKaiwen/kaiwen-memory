import * as React from 'react';
import { cn } from '../../lib/utils';

export type StateTone = 'neutral' | 'info' | 'warning' | 'danger';

const toneClass: Record<StateTone, string> = {
  neutral: 'text-muted-foreground',
  info: 'text-info',
  warning: 'text-warning',
  danger: 'text-danger',
};

export interface StatePanelProps extends Omit<React.ComponentProps<'div'>, 'title'> {
  /** Decorative icon (hidden from assistive technology; the title carries the meaning). */
  icon?: React.ReactNode;
  title: React.ReactNode;
  description?: React.ReactNode;
  /** Optional action area (buttons). */
  action?: React.ReactNode;
  tone?: StateTone;
  /** Heading level of the title (default 2); choose the level that fits the surrounding outline. */
  headingLevel?: 2 | 3 | 4;
}

/** Shared layout of every standard state (empty, error, permission, disconnected, read-only). */
export function StatePanel({
  icon,
  title,
  description,
  action,
  tone = 'neutral',
  headingLevel = 2,
  className,
  ...props
}: StatePanelProps) {
  return (
    <div
      data-slot="state-panel"
      className={cn(
        'flex flex-col items-center justify-center gap-3 rounded-lg border border-dashed p-8 text-center',
        className,
      )}
      {...props}
    >
      {icon ? (
        <div aria-hidden="true" className={cn('[&_svg]:size-8', toneClass[tone])}>
          {icon}
        </div>
      ) : null}
      {React.createElement(`h${headingLevel}`, { className: 'text-base font-medium' }, title)}
      {description ? (
        <p className="max-w-prose text-sm text-muted-foreground">{description}</p>
      ) : null}
      {action ? <div className="mt-1 flex flex-wrap justify-center gap-2">{action}</div> : null}
    </div>
  );
}
