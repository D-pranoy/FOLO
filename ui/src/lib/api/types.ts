// Short names for the generated contract types (schema.ts).

import type { components } from "./schema";

type Schemas = components["schemas"];

export type State = Schemas["State"];
export type Info = Schemas["Info"];
export type FlashWarning = Schemas["FlashWarning"];
export type ZonesDocument = Schemas["zones"];
export type ShowDocument = Schemas["show"];
export type ProvidersDocument = Schemas["providers"];
export type SourcesDocument = Schemas["sources"];
export type Zone = Schemas["Zone"];
export type Scene = Schemas["Scene"];
export type ProviderInstance = Schemas["ProviderInstance"];
export type Source = Schemas["Source"];

export type LiveClientMessage = Schemas["LiveClientMessage"];
export type LiveServerMessage = Schemas["LiveServerMessage"];
export type LiveStatus = Schemas["LiveStatus"];
export type Levels = Schemas["Levels"];
export type ConfigChanged = Schemas["ConfigChanged"];
export type LiveEvent = Schemas["Event"];
