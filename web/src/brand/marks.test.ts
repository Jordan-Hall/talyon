import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";

import { BrandMark } from "./marks";

it("shows Talyon's own mark, and another brand's first letter", () => {
  const drawn = (id: string, name: string) => renderToStaticMarkup(createElement(BrandMark, { id, name }));
  expect(drawn("talyon", "Talyon")).toContain("mark-talyon");
  expect(drawn("other", "other desk")).toContain(">O</span>");
  expect(drawn("constructor", "x")).toContain(">X</span>");
});
