import { describe, expect, it } from "vitest";
import { decodeJson } from "./decode";
import {
  chartDetailDecoder,
  chartDecoder,
  chartCatalogueDecoder,
  drawingDecoder,
  scriptDetailDecoder,
  scriptInputsDecoder,
} from "./markup";

describe("shared markup contracts", () => {
  it('rejects invalid catalogue identities and versions before charts can be selected', () => {
    const chart = {id: 4, owner: {id: 12, name: 'Trader'}, symbol: 'XAUUSD', timeframe: 'M15', visibility: 'private', live: false, version: 7};
    expect(decodeJson(chartDecoder, JSON.stringify(chart)).id).toBe(4);
    expect(decodeJson(chartCatalogueDecoder, JSON.stringify({charts: [chart]})).charts).toHaveLength(1);
    expect(() => decodeJson(chartCatalogueDecoder, JSON.stringify({charts: [chart, chart]}))).toThrow();
    expect(decodeJson(chartCatalogueDecoder, JSON.stringify({charts: []})).charts).toEqual([]);
    for (const patch of [{id: 0}, {id: 1.5}, {id: Number.MAX_SAFE_INTEGER + 1}, {owner: {id: 0, name: 'Trader'}}, {version: -1}, {version: 0.5}, {symbol: 'bad/symbol'}, {symbol: 'xauusd'}, {timeframe: 'H2'}]) {
      expect(() => decodeJson(chartDecoder, JSON.stringify({...chart, ...patch}))).toThrow();
    }
  });
  it("preserves member script values and rejects nested values", () => {
    expect(decodeJson(scriptInputsDecoder, '{"period":14,"enabled":true,"colour":"#ffaa00"}')).toEqual({period:14,enabled:true,colour:"#ffaa00"});
    expect(() => decodeJson(scriptInputsDecoder, '{"period":{"value":14}}')).toThrow();
  });
  it("checks drawing point arity and finite coordinates before rendering", () => {
    const drawing = {
      id: "line",
      kind: "trend",
      shape: "trend_line",
      points: [
        [1790784000, 2000],
        [1790784900, 2001],
      ],
      text: "Support",
      colour: null,
      width: 1,
      alert: false,
      timeframe: "M15",
      estimated: false,
    };
    expect(decodeJson(drawingDecoder, JSON.stringify(drawing))).toEqual(
      drawing,
    );
    for (const patch of [{id: '../line'}, {text: 'x'.repeat(201)}, {text: 'Hidden\u202e'}, {width: 0}, {colour: 'red'}, {timeframe: 'H2'}, {points: [[0, 2000], [1790784900, 2001]]}, {points: [[1790784000, -1], [1790784900, 2001]]}, {points: [[1790784000, 2000]]}, {shape: 'rect', alert: true}]) {
      expect(() => decodeJson(drawingDecoder, JSON.stringify({...drawing, ...patch}))).toThrow();
    }
    expect(() => decodeJson(chartDetailDecoder, JSON.stringify({chart: {id: 4, owner: {id: 12, name: 'Trader'}, symbol: 'XAUUSD', timeframe: 'M15', visibility: 'private', live: false, version: 7}, drawings: [drawing, drawing], copying: false, version: 7}))).toThrow();
    expect(() =>
      decodeJson(
        drawingDecoder,
        JSON.stringify({ ...drawing, points: [[1790784000]] }),
      ),
    ).toThrow();
    expect(() =>
      decodeJson(
        drawingDecoder,
        JSON.stringify({ ...drawing, points: [[1790784000, "2000"]] }),
      ),
    ).toThrow();
  });
  it("keeps ownership and copy state from the authenticated chart detail", () => {
    const chart = {
      id: 4,
      owner: { id: 12, name: "Trader" },
      symbol: "XAUUSD",
      timeframe: "M15",
      visibility: "followers",
      live: true,
      version: 7,
    };
    const detail = decodeJson(
      chartDetailDecoder,
      JSON.stringify({ chart, drawings: [], copying: true, version: 7 }),
    );
    expect(detail.chart.owner.id).toBe(12);
    expect(detail.copying).toBe(true);
    for (const patch of [{id: 0}, {id: Number.MAX_SAFE_INTEGER + 1}, {owner: {id: -1, name: 'Trader'}}, {version: 8}]) {
      expect(() => decodeJson(chartDetailDecoder, JSON.stringify({chart: {...chart, ...patch}, drawings: [], copying: true, version: 7}))).toThrow();
    }
    expect(() => decodeJson(chartDetailDecoder, JSON.stringify({chart: {...chart, version: 0.5}, drawings: [], copying: true, version: 0.5}))).toThrow();
    expect(() =>
      decodeJson(
        chartDetailDecoder,
        JSON.stringify({
          chart: { ...chart, visibility: "public" },
          drawings: [],
          copying: true,
          version: 7,
        }),
      ),
    ).toThrow();
  });
  it("decodes versioned script sources without interpreting source as HTML", () => {
    const source = '<script>alert("unsafe")</script>';
    const detail = decodeJson(
      scriptDetailDecoder,
      JSON.stringify({
        script: {
          id: 9,
          owner: { id: 12, name: "Trader" },
          name: "Lines",
          description: "",
          visibility: "private",
          version: 2,
          installed: false,
          mine: false,
        },
        source,
        versions: [{ version: 2, created_ms: 1790784000000 }],
      }),
    );
    expect(detail.source).toBe(source);
    expect(detail.versions[0]?.version).toBe(2);
  });
});
