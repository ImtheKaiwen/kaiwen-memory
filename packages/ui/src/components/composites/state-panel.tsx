import * as React from 'react';
import { cn } from '../../lib/utils';
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from '../ui/empty';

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

/**
 * Shared layout of every standard state (empty, error, permission, disconnected, read-only): a composition of
 * the official shadcn `Empty` parts. The title is a real heading (`Empty` renders a div).
 */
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
    <Empty data-slot="state-panel" className={cn('border border-dashed', className)} {...props}>
      <EmptyHeader>
        {icon ? (
          <EmptyMedia aria-hidden="true" className={cn('[&_svg]:size-8', toneClass[tone])}>
            {icon}
          </EmptyMedia>
        ) : null}
        <EmptyTitle role="heading" aria-level={headingLevel} className="text-base">
          {title}
        </EmptyTitle>
        {description ? <EmptyDescription>{description}</EmptyDescription> : null}
      </EmptyHeader>
      {action ? (
        <EmptyContent className="flex-row flex-wrap justify-center">{action}</EmptyContent>
      ) : null}
    </Empty>
  );
}
