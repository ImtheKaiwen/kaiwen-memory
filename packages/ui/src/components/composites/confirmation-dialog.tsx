import * as React from 'react';
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '../ui/alert-dialog';
import { Button } from '../ui/button';
import { Field, FieldLabel } from '../ui/field';
import { Input } from '../ui/input';

export interface ConfirmationDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description: React.ReactNode;
  confirmLabel: string;
  cancelLabel: string;
  onConfirm: () => void;
  destructive?: boolean;
  /**
   * Typed confirmation for destructive actions: the confirm button stays disabled until the user types
   * `phrase` exactly. `label` is the instruction shown above the field (translated by the caller).
   */
  typedConfirmation?: { phrase: string; label: string };
}

export function ConfirmationDialog({
  open,
  onOpenChange,
  title,
  description,
  confirmLabel,
  cancelLabel,
  onConfirm,
  destructive = false,
  typedConfirmation,
}: ConfirmationDialogProps) {
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent>
        {/* mounted only while open: the typed text resets on every opening */}
        <ConfirmationBody
          {...{
            title,
            description,
            confirmLabel,
            cancelLabel,
            onConfirm,
            destructive,
            typedConfirmation,
          }}
          close={() => onOpenChange(false)}
        />
      </AlertDialogContent>
    </AlertDialog>
  );
}

function ConfirmationBody({
  title,
  description,
  confirmLabel,
  cancelLabel,
  onConfirm,
  destructive,
  typedConfirmation,
  close,
}: Omit<ConfirmationDialogProps, 'open' | 'onOpenChange'> & { close: () => void }) {
  const [typed, setTyped] = React.useState('');
  const inputId = React.useId();
  const confirmable = !typedConfirmation || typed === typedConfirmation.phrase;
  return (
    <>
      <AlertDialogHeader>
        <AlertDialogTitle>{title}</AlertDialogTitle>
        <AlertDialogDescription>{description}</AlertDialogDescription>
      </AlertDialogHeader>
      {typedConfirmation ? (
        <Field>
          <FieldLabel htmlFor={inputId}>{typedConfirmation.label}</FieldLabel>
          <Input
            id={inputId}
            value={typed}
            autoComplete="off"
            spellCheck={false}
            onChange={(e) => setTyped(e.currentTarget.value)}
          />
        </Field>
      ) : null}
      <AlertDialogFooter>
        <AlertDialogCancel>{cancelLabel}</AlertDialogCancel>
        <Button
          variant={destructive ? 'destructive' : 'default'}
          disabled={!confirmable}
          onClick={() => {
            onConfirm();
            close();
          }}
        >
          {confirmLabel}
        </Button>
      </AlertDialogFooter>
    </>
  );
}
