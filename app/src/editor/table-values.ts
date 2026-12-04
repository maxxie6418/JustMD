export const columnTypes = ["text", "single_select", "multi_select", "date", "url"] as const;
export type ColumnType = (typeof columnTypes)[number];

export function cellValue(raw: string): string {
  return raw.replace(/\\\|/g, "|");
}

export function cellSource(value: string): string {
  return value.trim().replace(/\r?\n|\r/g, " ").replace(/\|/g, "\\|");
}
