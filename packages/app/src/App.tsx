import { QueryClientProvider } from '@tanstack/react-query';
import { createQueryClient } from '@kaiwen-technologies/api-client';
import { useState } from 'react';

/** Foundation placeholder; routes and providers arrive with WP-06H. No product page exists yet. */
export function App() {
  const [queryClient] = useState(createQueryClient);
  return (
    <QueryClientProvider client={queryClient}>
      <main>
        <h1>Kaiwen Memory</h1>
        <p>Frontend foundation. No product pages yet.</p>
      </main>
    </QueryClientProvider>
  );
}
