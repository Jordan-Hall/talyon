// Talyon itself, as opposed to a brand running on it. The site's pictures show
// Talyon's mark and its app under that name, so only Talyon's own pages use them.
import { siteOf, type Brand } from "../api/types";

export const isHouse = (brand: Brand) => siteOf(brand).name === "Talyon";

const WING = "M1 3L36 15.5V39C36 54 28.5 66 15 75C21.5 48 16.5 23 1 3ZM15 23C18 33 25 39 36 39V32Z";

/** The three talons. The wings take the text colour, so they read on light and dark. */
export function TalyonMark() {
  return (
    <svg viewBox="0 0 100 100" width={36} height={36} aria-hidden="true" className="mark-talyon">
      <path fill="currentColor" fillRule="evenodd" d={WING} />
      <path fill="currentColor" fillRule="evenodd" transform="matrix(-1 0 0 1 100 0)" d={WING} />
      <path className="mark-gold" d="M41 17.5L50 22.5L59 17.5V56C59 73 55.5 87 50 98C44.5 87 41 73 41 56Z" />
    </svg>
  );
}

/** A brand's mark when it has uploaded no logo: the talons, or its first letter. */
export function BrandMark({ brand }: { brand: Brand }) {
  if (isHouse(brand)) return <TalyonMark />;
  return <span className="brand-mark" aria-hidden="true">{siteOf(brand).name.charAt(0).toUpperCase()}</span>;
}
