// Typed consumer: compiled by `tsc --noEmit` against the INSTALLED tarball (never against src/).
import {
  ConflictError,
  KaiwenMemory,
  UnknownOutcomeError,
  type Memory,
  type MemoryWriteResult,
  type RedactionPlan,
} from '@kaiwen-technologies/memory';

const client = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:7878', token: 'kwn_synthetic' });

async function main(ws: string): Promise<void> {
  const created: MemoryWriteResult = await client.memories.create(ws, { title: 'synthetic', content: 'synthetic text' });
  const memory: Memory = created.memory;
  try {
    await client.memories.update(ws, memory.id, memory.revision, { content: 'edited' });
  } catch (e) {
    if (e instanceof ConflictError) console.log(e.expectedRevision, e.currentRevision);
    if (e instanceof UnknownOutcomeError) console.log(e.reason, e.idempotencyKey);
  }
  for await (const m of client.memories.iterate(ws, { limit: 50 }, { maxItems: 200 })) console.log(m.title);
  const plan: RedactionPlan = await client.redactions.plan(ws, { memory_ids: [memory.id] });
  console.log(plan.token);

  // @ts-expect-error the expected revision is mandatory
  await client.memories.update(ws, memory.id, { content: 'blind overwrite' });
  // @ts-expect-error maxItems is mandatory: there is no unbounded iteration
  client.memories.iterate(ws, {}, {});
  // @ts-expect-error a title is required
  await client.memories.create(ws, { content: 'no title' });
  // @ts-expect-error there is no one-call redaction
  await client.redactions.redact(ws, { memory_ids: [memory.id] });
}
void main;
