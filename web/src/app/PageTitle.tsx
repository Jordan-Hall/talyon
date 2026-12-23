import { createContext, useContext, type ReactNode } from "react";
import { createPortal } from "react-dom";

/** Where the member's frame shows the page's title. */
export const TitleSlot = createContext<HTMLElement | null>(null);
/** A page's one heading. In the member's frame it sits in the header, beside the account. */
export function PageTitle({ children, id = "page-title" }: { children: ReactNode; id?: string }) {
  const slot = useContext(TitleSlot);
  const heading = <h1 id={id}>{children}</h1>;
  return slot ? createPortal(heading, slot) : heading;
}
/** Whether the member's frame is around this page, so the page need not repeat the brand and its views. */
export function useFramed(): boolean { return useContext(TitleSlot) !== null; }
