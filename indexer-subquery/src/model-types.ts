/** One stored column of an entity, keyed by its Envio name (`creator_id` for the relation `creator`). */
export type ColumnModel = {
  readonly field: string;
  readonly kind: "scalar" | "enum" | "relation" | "list";
  /** a scalar, an enum or an entity name (the item type for a list) */
  readonly type: string;
  readonly nullable: boolean;
};

export type Model = Readonly<Record<string, Readonly<Record<string, ColumnModel>>>>;
