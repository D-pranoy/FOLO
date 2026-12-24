// How FOLO reaches a provider: the fields of its settings that a person can
// change, with the limits of specs/schema/providers.json. FOLO's own settings,
// so nothing here changes the device.
import type { ProviderInstance } from "../api/types";

type Value = string | number;

export type ConnectionField = {
  /** Its key in `settings`; `rate_hz` is the instance's own. */
  key: string;
  label: string;
  note?: string;
} & (
  | { kind: "text"; maxLength: number; required: boolean }
  | { kind: "number"; min: number; max: number; unit: string }
  | { kind: "choice"; options: readonly (readonly [string, string])[] }
);

const address = (key: string): ConnectionField => ({
  key,
  label: "Address",
  kind: "text",
  maxLength: 255,
  required: true,
});
const RATE: ConnectionField = {
  key: "rate_hz",
  label: "Rate",
  note: "The most often colors are sent.",
  kind: "number",
  min: 1,
  max: 100,
  unit: "Hz",
};

const FIELDS: Record<ProviderInstance["kind"], readonly ConnectionField[]> = {
  hyperion: [
    address("host"),
    { key: "port", label: "Port", kind: "number", min: 1, max: 65535, unit: "" },
    {
      key: "priority",
      label: "Priority",
      note: "Hyperion shows the source with the lowest number.",
      kind: "number",
      min: 1,
      max: 253,
      unit: "",
    },
    {
      key: "origin",
      label: "Shown as",
      note: "The name Hyperion lists FOLO under.",
      kind: "text",
      maxLength: 20,
      required: true,
    },
    RATE,
  ],
  wled: [
    address("host"),
    {
      key: "transport",
      label: "Sent with",
      kind: "choice",
      options: [
        ["ddp", "DDP"],
        ["dnrgb", "WLED UDP"],
      ],
    },
    {
      key: "timeout_s",
      label: "Timeout",
      note: "How long WLED waits before it goes back to its own light when FOLO stops.",
      kind: "number",
      min: 1,
      max: 255,
      unit: "s",
    },
    RATE,
  ],
  hue: [address("address"), RATE],
};

export const fieldsOf = (provider: Pick<ProviderInstance, "kind">): readonly ConnectionField[] => FIELDS[provider.kind];

export function valuesOf(provider: ProviderInstance): Record<string, Value> {
  const settings = provider.settings as unknown as Record<string, Value>;
  return Object.fromEntries(
    fieldsOf(provider).map(({ key }) => [key, key === "rate_hz" ? provider.rate_hz : (settings[key] ?? "")]),
  );
}

/** What is wrong with a typed value, or `null`. */
export function problemOf(field: ConnectionField, value: unknown): string | null {
  if (field.kind === "number") {
    const right = typeof value === "number" && Number.isInteger(value) && value >= field.min && value <= field.max;
    return right ? null : `${field.label}: a whole number from ${field.min} to ${field.max}`;
  }
  if (field.kind === "choice") return null;
  return field.required && !String(value ?? "").trim() ? `${field.label} is missing` : null;
}

/** The instance with a new name and connection. Everything else in it stays. */
export function withConnection(
  provider: ProviderInstance,
  name: string,
  values: Readonly<Record<string, Value>>,
): ProviderInstance {
  const settings = { ...provider.settings } as unknown as Record<string, Value>;
  let rate = provider.rate_hz;
  for (const field of fieldsOf(provider)) {
    const value = values[field.key];
    if (value === undefined) continue;
    if (field.key === "rate_hz") rate = Number(value);
    else settings[field.key] = typeof value === "string" ? value.trim() : value;
  }
  return {
    ...provider,
    name: name.trim() || provider.name,
    rate_hz: rate,
    settings: settings as unknown as ProviderInstance["settings"],
  };
}
