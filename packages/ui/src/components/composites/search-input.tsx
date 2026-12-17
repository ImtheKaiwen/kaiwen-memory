import { SearchIcon, XIcon } from 'lucide-react';
import * as React from 'react';
import { cn } from '../../lib/utils';
import { InputGroup, InputGroupAddon, InputGroupButton, InputGroupInput } from '../ui/input-group';

export interface SearchInputProps extends Omit<
  React.ComponentProps<'input'>,
  'value' | 'onChange' | 'type' | 'aria-label'
> {
  /** Accessible name (translated by the caller). */
  label: string;
  clearLabel: string;
  value: string;
  onValueChange: (value: string) => void;
}

/**
 * Thin wrapper over the official shadcn `InputGroup`: search icon, input and a clear button.
 * Escape clears the field.
 */
export function SearchInput({
  label,
  clearLabel,
  value,
  onValueChange,
  className,
  onKeyDown,
  ...props
}: SearchInputProps) {
  return (
    <div role="search" className={cn(className)} data-slot="search-input">
      <InputGroup>
        <InputGroupAddon>
          <SearchIcon aria-hidden="true" />
        </InputGroupAddon>
        <InputGroupInput
          type="search"
          aria-label={label}
          value={value}
          onChange={(e) => onValueChange(e.currentTarget.value)}
          onKeyDown={(e) => {
            onKeyDown?.(e);
            if (e.key === 'Escape' && value !== '') {
              e.preventDefault();
              e.stopPropagation();
              onValueChange('');
            }
          }}
          className="[&::-webkit-search-cancel-button]:hidden"
          {...props}
        />
        {value !== '' ? (
          <InputGroupAddon align="inline-end">
            <InputGroupButton
              size="icon-xs"
              aria-label={clearLabel}
              onClick={() => onValueChange('')}
            >
              <XIcon aria-hidden="true" />
            </InputGroupButton>
          </InputGroupAddon>
        ) : null}
      </InputGroup>
    </div>
  );
}
