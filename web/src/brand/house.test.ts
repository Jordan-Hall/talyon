import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";

import type { Brand } from "../api/types";
import { BrandMark } from "./house";

const brand = (id: string, name: string): Brand => ({ id, name, accent: "#D9A441", logo_url: null, registration: "closed" });

it("shows Talyon's own mark by its name, and another brand's first letter", () => {
  const drawn = (b: Brand) => renderToStaticMarkup(createElement(BrandMark, { brand: b }));
  expect(drawn(brand("jtrades", "Talyon"))).toContain("mark-talyon");
  expect(drawn(brand("talyon", "other desk"))).toContain(">O</span>");
});
