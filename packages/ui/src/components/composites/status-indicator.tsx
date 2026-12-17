import {
  CircleAlertIcon,
  CircleCheckIcon,
  CircleDashedIcon,
  InfoIcon,
  TriangleAlertIcon,
} from 'lucide-react';
import * as React from 'react';
import { cn } from '../../lib/utils';
import { Badge } from '../ui/badge';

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

/** Thin wrapper over the official shadcn `Badge`: semantic tone classes plus an icon and text. */
export function StatusIndicator({ status, label, className, ...props }: StatusIndicatorProps) {
  const Icon = icons[status];
  return (
    <Badge
      variant="secondary"
      data-slot="status-indicator"
      data-status={status}
      className={cn('h-auto gap-1.5 px-2.5 py-0.5', tone[status], className)}
      {...props}
    >
      <Icon aria-hidden="true" className="size-3.5 shrink-0" />
      {label}
    </Badge>
  );
}
