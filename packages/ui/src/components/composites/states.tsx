import {
  CircleAlertIcon,
  InboxIcon,
  LockIcon,
  PencilOffIcon,
  PlugZapIcon,
  type LucideIcon,
} from 'lucide-react';
import * as React from 'react';
import { Button } from '../ui/button';
import { Skeleton } from '../ui/skeleton';
import { Spinner } from '../ui/spinner';
import { cn } from '../../lib/utils';
import { StatePanel, type StatePanelProps } from './state-panel';

type StateProps = Omit<StatePanelProps, 'icon' | 'tone'> & { icon?: React.ReactNode };

function withIcon(Icon: LucideIcon, props: StateProps) {
  return { ...props, icon: props.icon ?? <Icon /> };
}

/** Nothing matches or nothing exists yet. Never use it for an unreachable daemon. */
export function EmptyState(props: StateProps) {
  return <StatePanel data-state="empty" tone="neutral" {...withIcon(InboxIcon, props)} />;
}

export interface LoadingStateProps extends Omit<React.ComponentProps<'div'>, 'children'> {
  /** Accessible text announced while loading (e.g. "Loading memories"). */
  label: string;
  rows?: number;
  /** `skeleton` (default) reserves layout with official Skeleton rows; `spinner` suits short, size-less waits. */
  variant?: 'skeleton' | 'spinner';
}

/** Loading composition over the official Skeleton and Spinner; one polite status announcement either way. */
export function LoadingState({
  label,
  rows = 3,
  variant = 'skeleton',
  className,
  ...props
}: LoadingStateProps) {
  return (
    <div
      role="status"
      aria-live="polite"
      aria-busy="true"
      data-state="loading"
      className={cn('flex flex-col gap-3', variant === 'spinner' && 'items-center p-6', className)}
      {...props}
    >
      <span className="sr-only">{label}</span>
      {variant === 'spinner' ? (
        <Spinner
          aria-label=""
          aria-hidden="true"
          role="presentation"
          className="size-6 text-muted-foreground"
        />
      ) : (
        Array.from({ length: rows }, (_, i) => (
          <Skeleton key={i} aria-hidden="true" className="h-10 w-full" />
        ))
      )}
    </div>
  );
}

export interface ErrorStateProps extends StateProps {
  /** Stable machine code shown as secondary text (e.g. an API error code). */
  code?: string;
  retryLabel?: string;
  onRetry?: () => void;
}

export function ErrorState({ code, retryLabel, onRetry, action, ...props }: ErrorStateProps) {
  return (
    <StatePanel
      role="alert"
      data-state="error"
      tone="danger"
      {...withIcon(CircleAlertIcon, props)}
      action={
        action ??
        (onRetry && retryLabel ? (
          <Button variant="outline" onClick={onRetry}>
            {retryLabel}
          </Button>
        ) : undefined)
      }
      description={
        <>
          {props.description}
          {code ? (
            <span className="mt-1 block font-mono text-xs text-muted-foreground">{code}</span>
          ) : null}
        </>
      }
    />
  );
}

/** The caller may not see this. Shows no private counts or names. */
export function PermissionDeniedState(props: StateProps) {
  return (
    <StatePanel data-state="permission-denied" tone="warning" {...withIcon(LockIcon, props)} />
  );
}

/** The daemon is unavailable. This is NOT an empty vault and must never look like one. */
export function DisconnectedState({
  retryLabel,
  onRetry,
  action,
  ...props
}: StateProps & { retryLabel?: string; onRetry?: () => void }) {
  return (
    <StatePanel
      role="alert"
      data-state="disconnected"
      tone="danger"
      {...withIcon(PlugZapIcon, props)}
      action={
        action ??
        (onRetry && retryLabel ? (
          <Button variant="outline" onClick={onRetry}>
            {retryLabel}
          </Button>
        ) : undefined)
      }
    />
  );
}

/** Content is visible but cannot be changed (viewer role, locked or archived record). */
export function ReadOnlyState(props: StateProps) {
  return <StatePanel data-state="read-only" tone="info" {...withIcon(PencilOffIcon, props)} />;
}
