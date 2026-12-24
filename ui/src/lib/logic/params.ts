// What the effect's parameter schema says about a field (specs/schema/show.json),
// as the node serves it with the state.
export interface Range {
  min: number;
  max: number;
}

interface NumberSchema {
  minimum?: number;
  maximum?: number;
}

export interface ParamsSchema {
  properties?: Record<string, NumberSchema>;
  "x-folo-band"?: { low: string; high: string; ratio: number };
  "x-folo-thresholds"?: {
    gap?: number;
    by_trigger?: Record<string, Record<string, NumberSchema>>;
    otherwise?: Record<string, NumberSchema>;
  };
}

/**
 * The limits of `key`, or `fallback` where the schema has none. Thresholds and
 * ceilings depend on the trigger.
 */
export function rangeOf(schema: ParamsSchema | undefined, key: string, fallback: Range, trigger?: string): Range {
  const rules = schema?.["x-folo-thresholds"];
  const byTrigger = trigger ? (rules?.by_trigger?.[trigger] ?? rules?.otherwise)?.[key] : undefined;
  const field = byTrigger ?? schema?.properties?.[key];
  return { min: field?.minimum ?? fallback.min, max: field?.maximum ?? fallback.max };
}
