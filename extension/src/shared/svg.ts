/** Builds an SVG element from trusted, static markup without assigning HTML strings. */
export function svgElement(markup: string): Element {
  // The HTML parser puts <svg> in the SVG namespace even when the markup has no xmlns.
  const doc = new DOMParser().parseFromString(markup, "text/html");
  return document.importNode(doc.body.firstElementChild as Element, true);
}
