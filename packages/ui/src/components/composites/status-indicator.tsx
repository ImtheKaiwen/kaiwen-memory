import {
  CircleAlertIcon,
  CircleCheckIcon,
  CircleDashedIcon,
  InfoIcon,
  TriangleAlertIcon,
} from 'lucide-react';
import * as React from 'react';
import { cn } from '../../lib/utils';

export type Status = 'success' | 'warning' | 'info' | 'danger' | 'neutral';

const icons = {
  success: CircleCheckIcon,
  warning: TriangleAlertIcon,
  info: InfoIcon,
  danger: CircleAlertIcon,
  neutral: CircleDashedIcon,
} as const;

const tone: Record<Status, string> = {
  success: 'bg-success-subtle text-success',
  warning: 'bg-warning-subtle text-warning',
  info: 'bg-info-subtle text-info',
  danger: 'bg-danger-subtle text-danger',
  neutral: 'bg-muted text-muted-foreground',
};

export interface StatusIndicatorProps extends Omit<React.ComponentProps<'span'>, 'children'> {
  status: Status;
  /** Visible text. Status is never conveyed by colour alone: icon shape plus this text. */
  label: string;
}

export function StatusIndicator({ status, label, className, ...props }: StatusIndicatorProps) {
  const Icon = icons[status];
  return (
    <span
      data-slot="status-indicator"
      data-status={status}
      className={cn(
        'inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-medium',
        tone[status],
        className,
      )}
      {...props}
    >
      <Icon aria-hidden="true" className="size-3.5 shrink-0" />
      {label}
    </span>
  );
}
