import { useMemo } from "react";
import { readTable, type PineTable, type ScriptTable } from "./pineTable";

/** Scripts' tables over the price, each in the corner it asked for. They never take a press meant for the chart. */
export function ScriptTables({ scripts, width, height }: { scripts: { title: string; tables?: PineTable[] | undefined }[]; width: number; height: number }) {
  const places = useMemo(() => {
    const by = new Map<string, { title: string; table: ScriptTable }[]>();
    for (const s of scripts) for (const t of (s.tables ?? []).slice(0, 8)) {
      const table = readTable(t);
      if (!table) continue;
      const at = `${table.down} ${table.across}`;
      by.set(at, [...(by.get(at) ?? []), { title: s.title, table }]);
    }
    return [...by];
  }, [scripts]);
  if (!places.length || width <= 0) return null;
  return (
    <div className="uc-script-tables" style={{ width, height }}>
      {places.map(([at, tables]) => (
        <div key={at} className={`uc-script-tables-at ${at}`}>
          {tables.map(({ title, table }, i) => (
            <table key={i} aria-label={`Table from ${title}`}>
              <tbody>
                {table.rows.map((row, r) => (
                  <tr key={r}>
                    {row.map((c, k) => <td key={k} style={{ background: c.ground ?? undefined, color: c.ink ?? undefined }}>{c.text}</td>)}
                  </tr>
                ))}
              </tbody>
            </table>
          ))}
        </div>
      ))}
    </div>
  );
}
