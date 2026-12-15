/** Same shape as a catalogue, with every leaf widened to `string`. */
export type DeepString<T> = {
  -readonly [K in keyof T]: T[K] extends string ? string : DeepString<T[K]>;
};
