import * as React from 'react';
import { cn } from '../../lib/utils';
import { Label } from '../ui/label';

export interface FieldControlProps {
  id: string;
  'aria-describedby'?: string;
  'aria-invalid'?: true;
  'aria-required'?: true;
}

export interface FormFieldProps extends Omit<React.ComponentProps<'div'>, 'children'> {
  label: React.ReactNode;
  description?: React.ReactNode;
  /** Validation message; setting it marks the control invalid and announces the message. */
  error?: React.ReactNode;
  required?: boolean;
  /** Text marking a required field for assistive technology (translated by the caller). */
  requiredLabel?: string;
  /** Receives the wiring (id, aria-describedby, aria-invalid, aria-required) to spread on the control. */
  children: (control: FieldControlProps) => React.ReactNode;
}

/** Label + control + description + error with the aria wiring done once. */
export function FormField({
  label,
  description,
  error,
  required,
  requiredLabel,
  children,
  className,
  ...props
}: FormFieldProps) {
  const uid = React.useId();
  const id = `${uid}-control`;
  const descriptionId = description ? `${uid}-description` : undefined;
  const errorId = error ? `${uid}-error` : undefined;
  const describedBy = [descriptionId, errorId].filter(Boolean).join(' ') || undefined;
  const control: FieldControlProps = {
    id,
    ...(describedBy ? { 'aria-describedby': describedBy } : {}),
    ...(error ? { 'aria-invalid': true as const } : {}),
    ...(required ? { 'aria-required': true as const } : {}),
  };
  return (
    <div data-slot="form-field" className={cn('grid gap-2', className)} {...props}>
      <Label htmlFor={id}>
        {label}
        {required ? (
          <>
            <span aria-hidden="true" className="text-danger">
              *
            </span>
            {requiredLabel ? <span className="sr-only">{requiredLabel}</span> : null}
          </>
        ) : null}
      </Label>
      {children(control)}
      {description ? (
        <p id={descriptionId} className="text-sm text-muted-foreground">
          {description}
        </p>
      ) : null}
      {error ? (
        <p id={errorId} role="alert" className="text-sm font-medium text-danger">
          {error}
        </p>
      ) : null}
    </div>
  );
}
