import * as React from 'react';
import { cn } from '../../lib/utils';
import { Field, FieldDescription, FieldError, FieldLabel } from '../ui/field';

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

/**
 * Thin compatibility wrapper over the official shadcn `Field` (label, description, error): the render-prop
 * hands the control its id and aria wiring so callers cannot forget it.
 */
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
    <Field
      data-slot="form-field"
      data-invalid={error ? true : undefined}
      className={cn(className)}
      {...props}
    >
      <FieldLabel htmlFor={id}>
        {label}
        {required ? (
          <>
            <span aria-hidden="true" className="text-danger">
              *
            </span>
            {requiredLabel ? <span className="sr-only">{requiredLabel}</span> : null}
          </>
        ) : null}
      </FieldLabel>
      {children(control)}
      {description ? <FieldDescription id={descriptionId}>{description}</FieldDescription> : null}
      {error ? <FieldError id={errorId}>{error}</FieldError> : null}
    </Field>
  );
}
