// The root of every public page. It carries the look itself, because these
// pages also open inside the member frame.

import "./site.css";
import type { ReactNode } from "react";
import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { useDark } from "../app/theme";

export const CODE_URL = "https://github.com/Jordan-Hall/talyon";

export function SitePage({ children }: { children: ReactNode }) {
  const { brand } = useApp();
  return (
    <div className={siteOf(brand).partners ? "st st-page" : "st st-page st-branded"} data-dark={useDark()}>
      {children}
    </div>
  );
}
