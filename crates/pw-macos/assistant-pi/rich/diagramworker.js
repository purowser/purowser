// Draws the diagrams in Paw's answers: Mermaid, in a worker of its own.
// - It needs no page: the library measures text with its own font tables and gives the drawing as SVG text.
// - The browser serves this file with a content policy that allows nothing (`DRAWING_POLICY` in `assistant.rs`): what a
//   diagram's source could ever make run here can't fetch, load, connect or start anything, and there is no page and no
//   browser channel in a worker.
// - The panel shows the result as a picture, where no script runs and nothing is loaded.
// In: { source, width, dark }. Out: { svg, width, height, least } (the smallest scale it can still be read at), or
// { error }.
import mermaid from "mermaid";

const FONT = '-apple-system, "Helvetica Neue", sans-serif';
// The panel's colours (`panel.css`), and eight pairs of a fill and the line that belongs to it.
const LIGHT = {
  ink: "#1b1c1f", soft: "#62666d", sheet: "#ffffff", quiet: "#f3f4f6", edge: "#d5d8dd",
  fills: ["#dfe9fc", "#fde8d6", "#dcf1e4", "#f8dfe9", "#e9e2f8", "#faf0cd", "#d9eef7", "#e6e8ea"],
  lines: ["#2f6fde", "#d9722a", "#2f9460", "#b83f6b", "#7657c4", "#a88512", "#2787ae", "#6b7278"],
};
const DARK = {
  ink: "#ecedef", soft: "#9da1a8", sheet: "#27292d", quiet: "#303338", edge: "#4a4e55",
  fills: ["#2c3e61", "#573721", "#234936", "#592f41", "#403562", "#4d431c", "#234757", "#43474c"],
  lines: ["#74a2f5", "#ee9a5b", "#5dbb8a", "#dd7ba1", "#a68fe0", "#cfae45", "#61b4d6", "#9aa1a8"],
};
const times = (n, colors) => Array.from({ length: n }, (_, i) => colors[i % colors.length]);

const settings = (source, dark, width, words) => {
  const c = dark ? DARK : LIGHT;
  // Curves that lie over each other need the lines' colours; boxes with words in them, the fills'.
  const areas = /^\s*radar/m.test(source) ? c.lines : c.fills;
  const least = Math.max(300, width);
  return {
    theme: "base",
    fontFamily: FONT,
    themeVariables: {
      darkMode: dark, fontFamily: FONT, fontSize: "13px", background: c.sheet, textColor: c.ink, titleColor: c.ink,
      primaryColor: c.fills[0], primaryTextColor: c.ink, primaryBorderColor: c.lines[0], lineColor: c.soft,
      secondaryColor: c.fills[1], secondaryBorderColor: c.lines[1], secondaryTextColor: c.ink,
      tertiaryColor: c.quiet, tertiaryBorderColor: c.edge, tertiaryTextColor: c.ink,
      noteBkgColor: c.fills[5], noteBorderColor: c.lines[5], noteTextColor: c.ink,
      cScale: times(12, areas), cScaleInv: times(12, c.lines), cScaleLabel: times(12, [c.ink]),
      seriesColorArray: times(12, c.lines), plotColorArray: times(12, c.lines),
      borderColorArray: times(12, c.lines), bkgColorArray: times(12, c.fills),
      radar: { axisColor: c.soft, graticuleColor: c.edge, graticuleOpacity: 0.2, curveOpacity: 0.35 },
      git: times(8, c.lines), gitInv: times(8, c.fills), gitTextInk: c.ink,
      ...Object.fromEntries(times(8, c.fills).map((fill, i) => ["gitBranchLabelBkg" + i, fill])),
    },
    flowchart: { wrappingWidth: words },
    sequence: {
      actorMargin: 18, width: 96, height: 34, boxMargin: 6, messageMargin: 28, diagramMarginX: 6, diagramMarginY: 6,
      mirrorActors: false, wrap: true, noteMargin: 6, actorFontSize: 13, messageFontSize: 12, noteFontSize: 12,
    },
    gantt: {
      axisFormat: "%d %b", topPadding: 34, leftPadding: 62, gridLineStartPadding: 28, barHeight: 18, fontSize: 11,
      sectionFontSize: 11, numberSectionStyles: 2,
    },
    timeline: { leftMargin: 12, width: 110, height: 34, diagramMarginX: 6, diagramMarginY: 6 },
    journey: { leftMargin: 70, width: 92, height: 50, diagramMarginX: 6, diagramMarginY: 6, taskMargin: 12 },
    xyChart: { width: least, height: 230 },
    quadrantChart: { chartWidth: least, chartHeight: least },
    sankey: { width: least, height: 240 },
    radar: { width: least, height: 280 },
    treemap: { nodeWidth: Math.round(least / 10), nodeHeight: 20 },
    // A diagram's own settings may not change how it looks beside the rest of the chat.
    secure: ["theme", "themeVariables", "fontFamily", "themeCSS", "fontSize"],
    limits: { maxSourceLength: 20000, maxEdges: 400, maxNodes: 300, maxOutputLength: 1500000 },
  };
};
// Shapes are still told apart where words would be too small.
const SHAPES = /^(?:pie|venn|treemap|quadrant|radar)/i;

let drawn = 0;
onmessage = async ({ data: { source, width, dark } }) => {
  try {
    const wide = /^\s*gantt\b/m.test(source) ? 560 : width;
    const draw = (words) =>
      mermaid.render("d" + ++drawn, source, { availableWidth: wide, config: settings(source, dark, width, words) });
    // The words of a flow chart's boxes: long lines where there is room for them, short ones (as wide as the smallest
    // box) where the chart would be wider than the panel.
    let r = await draw(160);
    if (r.width > width && /^(?:flowchart|graph)/i.test(r.diagramType)) r = await draw(120);
    postMessage({ svg: r.svg, width: r.width, height: r.height, least: SHAPES.test(r.diagramType) ? 0.45 : 0.72 });
  } catch (e) {
    postMessage({ error: String((e && e.message) || e) });
  }
};
