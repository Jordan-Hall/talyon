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

/** A picture of the app. `eager` is for the one a visitor sees first. */
export function Shot({ src, alt, size, eager, className = "st-shot" }: {
  src: string;
  alt: string;
  size: readonly [width: number, height: number];
  eager?: boolean;
  className?: string;
}) {
  return <img className={className} src={src} alt={alt} width={size[0]} height={size[1]} loading={eager ? "eager" : "lazy"} decoding="async" />;
}

export function Handset({ src, alt, eager }: { src: string; alt: string; eager?: boolean }) {
  return (
    <div className="st-handset">
      <img src={src} alt={alt} width={600} height={1298} loading={eager ? "eager" : "lazy"} decoding="async" />
    </div>
  );
}
