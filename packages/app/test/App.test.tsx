import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { App } from '../src';

describe('App', () => {
  it('renders the foundation placeholder', () => {
    render(<App />);
    expect(screen.getByRole('heading', { name: 'Kaiwen Memory' })).toBeInTheDocument();
  });
});
