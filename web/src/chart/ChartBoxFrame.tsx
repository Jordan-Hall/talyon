import { useRef, useState } from "react";

import { type BoxGrip, type ChartBox, dragBox } from "./chartBox";

const GRIPS: BoxGrip[] = ["n", "s", "w", "e", "nw", "ne", "sw", "se"];
const ARROWS: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
const STEP = 12;

/**
 * The name and handles of a study placed on the chart. Dragging the name moves
 * it; pressing the name shows the handles that size it. The chart draws the
 * study itself, underneath.
 */
export function ChartBoxFrame({ name, box, plotW, plotH, selected, onSelect, onChange, resetLabel = "Standard place", onReset, onRemove }: {
  readonly name: string;
  readonly box: ChartBox;
  readonly plotW: number;
  readonly plotH: number;
  readonly selected: boolean;
  readonly onSelect: (selected: boolean) => void;
  readonly onChange: (box: ChartBox) => void;
  readonly resetLabel?: string;
  readonly onReset: () => void;
  /** Left out when it is turned off somewhere else. */
  readonly onRemove?: () => void;
}) {
  const held = useRef<{ id: number; grip: BoxGrip; x: number; y: number; from: ChartBox; moved: boolean } | null>(null);
  const top = box.y * plotH;
  const right = (box.x + box.w) * plotW;

  return (
    <div
      className={`uc-box${selected ? " is-selected" : ""}`}
      style={{ left: box.x * plotW, top, width: box.w * plotW, height: box.h * plotH }}
      onPointerDown={(e) => {
        const at = (e.target as HTMLElement).closest<HTMLElement>("[data-grip]");
        if (!at || held.current || e.button > 0) return;
        e.stopPropagation();
        held.current = { id: e.pointerId, grip: at.dataset.grip as BoxGrip, x: e.clientX, y: e.clientY, from: box, moved: false };
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        const h = held.current;
        if (!h || h.id !== e.pointerId) return;
        const dx = e.clientX - h.x;
        const dy = e.clientY - h.y;
        if (!h.moved && Math.hypot(dx, dy) < 5) return;
        h.moved = true;
        onChange(dragBox(h.from, h.grip, dx, dy, plotW, plotH));
      }}
      onPointerUp={(e) => {
        const h = held.current;
        if (!h || h.id !== e.pointerId) return;
        held.current = null;
        if (h.moved) onSelect(true);
        else if (h.grip === "move") onSelect(!selected);
      }}
      onPointerCancel={(e) => {
        const h = held.current;
        if (!h || h.id !== e.pointerId) return;
        held.current = null;
        onChange(h.from);
      }}
    >
      {selected ? <div className="uc-box-body" data-grip="move" /> : null}
      <button
        type="button"
        className="uc-box-name"
        data-grip="move"
        aria-pressed={selected}
        title="Drag to move. Press to change the size. Arrow keys move it, Shift and arrows size it."
        onClick={(e) => {
          // A pointer press is handled above. This is Enter, Space or a screen reader.
          if (e.detail === 0) onSelect(!selected);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") onSelect(false);
          const by = ARROWS[e.key];
          if (!by) return;
          e.preventDefault();
          e.stopPropagation();
          onChange(dragBox(box, e.shiftKey ? "se" : "move", by[0] * STEP, by[1] * STEP, plotW, plotH));
        }}
      >
        <span aria-hidden="true">⠿ </span>{name}
      </button>
      {selected ? (
        <>
          {GRIPS.map((g) => <i key={g} className={`uc-box-grip at-${g}`} data-grip={g} />)}
          <div className={`uc-box-bar${top < 60 ? " is-below" : ""}${right < 240 ? " is-left" : ""}`} role="toolbar" aria-label={`${name} placement`}>
            <button type="button" onClick={() => onChange({ ...box, x: 0, w: 1 })}>Full width</button>
            <button type="button" onClick={onReset}>{resetLabel}</button>
            {onRemove ? <button type="button" onClick={onRemove}>Turn off</button> : null}
          </div>
        </>
      ) : null}
    </div>
  );
}

/** The name on a study's own pane. Press it, or drag it, to put the study on the chart. */
export function PaneHandle({ name, top, right, onLift }: {
  readonly name: string;
  readonly top: number;
  readonly right: number;
  /** Where its corner was dropped on the chart, or null when it was only pressed. */
  readonly onLift: (at: { x: number; y: number } | null) => void;
}) {
  const held = useRef<{ id: number; x: number; y: number } | null>(null);
  const [by, setBy] = useState<{ x: number; y: number } | null>(null);
  return (
    <button
      type="button"
      className={`uc-box-name uc-pane-handle${by ? " is-held" : ""}`}
      style={{ top: top + 2, right: right + 4, transform: by ? `translate(${by.x}px, ${by.y}px)` : undefined }}
      aria-label={`Move ${name}`}
      title={`Move ${name} onto the chart. Press, or drag it there.`}
      onPointerDown={(e) => {
        if (held.current || e.button > 0) return;
        e.stopPropagation();
        held.current = { id: e.pointerId, x: e.clientX, y: e.clientY };
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        const h = held.current;
        if (!h || h.id !== e.pointerId) return;
        const [x, y] = [e.clientX - h.x, e.clientY - h.y];
        if (by || Math.hypot(x, y) >= 5) setBy({ x, y });
      }}
      onPointerUp={(e) => {
        const h = held.current;
        if (!h || h.id !== e.pointerId) return;
        held.current = null;
        setBy(null);
        if (!by) return onLift(null);
        const chart = e.currentTarget.parentElement!.getBoundingClientRect();
        // Let go below the candles: it stays in its pane.
        if (e.clientY - chart.top < top) onLift({ x: e.clientX - chart.left, y: e.clientY - chart.top });
      }}
      onPointerCancel={() => {
        held.current = null;
        setBy(null);
      }}
      onClick={(e) => {
        // A pointer press is handled above. This is Enter, Space or a screen reader.
        if (e.detail === 0) onLift(null);
      }}
    >
      <span aria-hidden="true">⠿ </span>{by ? name : "Move"}
    </button>
  );
}
