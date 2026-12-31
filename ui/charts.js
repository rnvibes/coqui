// Apache ECharts hydration for Coqui's declarative `<chart>` / `@(chart ...)` primitives.

import * as echarts from 'echarts/core';
import {
  BarChart,
  BoxplotChart,
  CandlestickChart,
  FunnelChart,
  GaugeChart,
  GraphChart,
  HeatmapChart,
  LineChart,
  PieChart,
  RadarChart,
  SankeyChart,
  ScatterChart,
  SunburstChart,
  TreemapChart,
} from 'echarts/charts';
import {
  DatasetComponent,
  DataZoomComponent,
  GridComponent,
  LegendComponent,
  MarkLineComponent,
  MarkPointComponent,
  RadarComponent,
  TitleComponent,
  ToolboxComponent,
  TooltipComponent,
  VisualMapComponent,
} from 'echarts/components';
import { CanvasRenderer, SVGRenderer } from 'echarts/renderers';

echarts.use([
  LineChart,
  BarChart,
  ScatterChart,
  PieChart,
  RadarChart,
  FunnelChart,
  GaugeChart,
  HeatmapChart,
  TreemapChart,
  SankeyChart,
  BoxplotChart,
  CandlestickChart,
  GraphChart,
  SunburstChart,
  TitleComponent,
  TooltipComponent,
  LegendComponent,
  GridComponent,
  RadarComponent,
  VisualMapComponent,
  ToolboxComponent,
  DataZoomComponent,
  MarkLineComponent,
  MarkPointComponent,
  DatasetComponent,
  SVGRenderer,
  CanvasRenderer,
]);

const PALETTE = [
  '#5470c6',
  '#91cc75',
  '#fac858',
  '#ee6666',
  '#73c0de',
  '#3ba272',
  '#fc8452',
  '#9a60b4',
  '#ea7ccc',
];

function cssVar(name, fallback) {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return v || fallback;
}

function themeTokens() {
  const accent = cssVar('--accent', '#5470c6');
  return {
    text: cssVar('--text-main', '#222222'),
    muted: cssVar('--text-muted', '#666666'),
    border: cssVar('--border', '#cccccc'),
    surface: cssVar('--bg-surface', '#ffffff'),
    accent,
    colors: [accent, ...PALETTE.filter((c) => c.toLowerCase() !== accent.toLowerCase())],
  };
}

function niceMax(values) {
  let hi = 0;
  for (const v of values) {
    if (typeof v === 'number' && Number.isFinite(v) && v > hi) hi = v;
  }
  if (hi <= 0) return 100;
  if (hi <= 1) return 1;
  const mag = 10 ** Math.floor(Math.log10(hi));
  const norm = hi / mag;
  const step = norm <= 1.2 ? 1.2 : norm <= 2 ? 2 : norm <= 5 ? 5 : 10;
  return Math.ceil((hi / (step * mag)) * 10) / 10 * (step * mag);
}

function deepMerge(target, source) {
  if (!source || typeof source !== 'object' || Array.isArray(source)) return source;
  const out = { ...target };
  for (const [k, v] of Object.entries(source)) {
    if (v && typeof v === 'object' && !Array.isArray(v) && out[k] && typeof out[k] === 'object' && !Array.isArray(out[k])) {
      out[k] = deepMerge(out[k], v);
    } else {
      out[k] = v;
    }
  }
  return out;
}

function buildOption(spec, tokens) {
  const type = spec.type || 'line';
  const base = {
    color: tokens.colors,
    backgroundColor: 'transparent',
    textStyle: { color: tokens.text, fontFamily: 'inherit' },
    tooltip: {
      trigger: ['line', 'bar', 'area', 'candlestick', 'boxplot'].includes(type) ? 'axis' : 'item',
      backgroundColor: tokens.surface,
      borderColor: tokens.border,
      textStyle: { color: tokens.text },
    },
  };

  if (spec.title || spec.subtitle) {
    base.title = {
      text: spec.title || '',
      subtext: spec.subtitle || '',
      left: 'left',
      textStyle: { color: tokens.text, fontSize: 14, fontWeight: 600 },
      subtextStyle: { color: tokens.muted, fontSize: 12 },
    };
  }

  if (spec.toolbox) {
    base.toolbox = {
      right: 8,
      feature: {
        saveAsImage: { title: 'Save image' },
      },
      iconStyle: { borderColor: tokens.muted },
    };
  }

  const hasTitle = Boolean(spec.title || spec.subtitle);
  const seriesList = Array.isArray(spec.series) ? spec.series : [];
  const dataList = Array.isArray(spec.data) ? spec.data : [];

  const wantLegend =
    spec.legend !== undefined
      ? Boolean(spec.legend)
      : seriesList.length >= 2 || ['pie', 'donut', 'funnel'].includes(type);
  if (wantLegend) {
    base.legend = {
      bottom: 0,
      textStyle: { color: tokens.muted },
    };
  }

  // ---- Radar / Spider ----
  if (type === 'radar') {
    let indicators = Array.isArray(spec.axes) ? spec.axes.map((a) => ({ ...a })) : [];
    let radarSeries = seriesList;
    if (indicators.length === 0 && dataList.length > 0) {
      indicators = dataList.map((d) => ({ name: String(d.name ?? '') }));
      if (radarSeries.length === 0) {
        radarSeries = [{ name: spec.title || 'Value', data: dataList.map((d) => Number(d.value ?? 0)), area: spec.area ?? true }];
      }
    }
    const allNums = radarSeries.flatMap((s) => (Array.isArray(s.data) ? s.data : []));
    const inferredMax = niceMax(allNums);
    indicators = indicators.map((ind) => (ind.max !== undefined ? ind : { ...ind, max: inferredMax }));

    base.radar = {
      indicator: indicators,
      center: ['50%', hasTitle ? '54%' : '50%'],
      radius: wantLegend ? '62%' : '68%',
      axisName: { color: tokens.text },
      splitLine: { lineStyle: { color: tokens.border, opacity: 0.6 } },
      splitArea: { areaStyle: { color: ['transparent'] } },
      axisLine: { lineStyle: { color: tokens.border, opacity: 0.6 } },
    };
    base.series = [
      {
        type: 'radar',
        data: radarSeries.map((s) => {
          const item = {
            name: s.name || '',
            value: Array.isArray(s.data) ? s.data : [],
          };
          if (s.color) item.itemStyle = { color: s.color };
          if (s.area || spec.area) item.areaStyle = { opacity: 0.22 };
          return item;
        }),
      },
    ];
    return spec.rawOption ? deepMerge(base, spec.rawOption) : base;
  }

  // ---- Pie / Donut ----
  if (type === 'pie' || type === 'donut') {
    const items = dataList.length > 0 ? dataList : seriesList[0]?.data || [];
    base.series = [
      {
        name: spec.title || '',
        type: 'pie',
        radius: type === 'donut' ? ['44%', '70%'] : '68%',
        center: ['50%', hasTitle ? '53%' : '48%'],
        label: { color: tokens.text },
        data: items.map((d) => {
          const item = typeof d === 'object' && d !== null ? { name: d.name, value: d.value } : { name: '', value: d };
          if (d?.color) item.itemStyle = { color: d.color };
          return item;
        }),
      },
    ];
    return spec.rawOption ? deepMerge(base, spec.rawOption) : base;
  }

  // ---- Funnel ----
  if (type === 'funnel') {
    const items = dataList.length > 0 ? dataList : seriesList[0]?.data || [];
    base.series = [
      {
        name: spec.title || '',
        type: 'funnel',
        top: hasTitle ? 48 : 20,
        bottom: wantLegend ? 36 : 16,
        label: { color: tokens.text },
        data: items,
      },
    ];
    return spec.rawOption ? deepMerge(base, spec.rawOption) : base;
  }

  // ---- Gauge ----
  if (type === 'gauge') {
    const items = dataList.length > 0 ? dataList : [{ name: spec.title || '', value: Number(seriesList[0]?.data?.[0] ?? 0) }];
    base.series = [
      {
        type: 'gauge',
        detail: { color: tokens.text, formatter: '{value}' },
        title: { color: tokens.muted },
        data: items,
      },
    ];
    return spec.rawOption ? deepMerge(base, spec.rawOption) : base;
  }

  // ---- Treemap / Sunburst ----
  if (type === 'treemap' || type === 'sunburst') {
    base.series = [
      {
        type,
        top: hasTitle ? 40 : 12,
        data: dataList,
      },
    ];
    return spec.rawOption ? deepMerge(base, spec.rawOption) : base;
  }

  // ---- Sankey / Graph ----
  if (type === 'sankey' || type === 'graph') {
    base.series = [
      {
        type,
        layout: type === 'graph' ? 'force' : undefined,
        data: Array.isArray(spec.nodes) ? spec.nodes : dataList,
        links: Array.isArray(spec.links) ? spec.links : [],
        label: { color: tokens.text },
        lineStyle: { color: 'source', curveness: 0.4 },
      },
    ];
    return spec.rawOption ? deepMerge(base, spec.rawOption) : base;
  }

  // ---- Heatmap ----
  if (type === 'heatmap') {
    const pts = seriesList[0]?.data || dataList;
    const vals = pts.map((p) => (Array.isArray(p) ? Number(p[2] ?? 0) : 0));
    // room under the grid for the day labels and, below them, the scale of colours
    base.grid = { top: hasTitle ? 48 : 20, right: 20, bottom: 80, left: 60 };
    base.xAxis = { type: 'category', data: spec.x || [], axisLabel: { color: tokens.muted } };
    base.yAxis = { type: 'category', data: spec.y || [], axisLabel: { color: tokens.muted } };
    base.visualMap = {
      min: Math.min(0, ...vals),
      max: Math.max(1, ...vals),
      calculable: true,
      orient: 'horizontal',
      left: 'center',
      bottom: 0,
      textStyle: { color: tokens.muted },
    };
    base.series = [{ type: 'heatmap', data: pts, label: { show: pts.length <= 64 } }];
    return spec.rawOption ? deepMerge(base, spec.rawOption) : base;
  }

  // ---- Cartesian: line, area, bar, scatter, boxplot, candlestick ----
  let xCats = Array.isArray(spec.x) ? spec.x : null;
  let cartSeries = seriesList;
  if (cartSeries.length === 0 && dataList.length > 0) {
    if (typeof dataList[0] === 'object' && dataList[0] !== null && 'name' in dataList[0]) {
      xCats = xCats || dataList.map((d) => String(d.name ?? ''));
      cartSeries = [{ name: spec.title || '', data: dataList.map((d) => d.value) }];
    } else {
      cartSeries = [{ name: spec.title || '', data: dataList }];
    }
  }

  const catAxis = {
    type: type === 'scatter' && !xCats ? 'value' : 'category',
    data: xCats || undefined,
    name: spec.xLabel || undefined,
    // under the axis, in the middle: at its end the name runs off the chart's right edge
    nameLocation: spec.horizontal ? undefined : 'middle',
    nameGap: spec.horizontal ? undefined : 28,
    nameTextStyle: { color: tokens.muted },
    axisLine: { lineStyle: { color: tokens.border } },
    axisLabel: { color: tokens.muted },
    splitLine: { lineStyle: { color: tokens.border, opacity: 0.35 } },
  };
  const valAxis = {
    type: 'value',
    name: spec.yLabel || undefined,
    nameTextStyle: { color: tokens.muted },
    min: spec.yMin !== undefined ? spec.yMin : undefined,
    max: spec.yMax !== undefined ? spec.yMax : undefined,
    axisLine: { lineStyle: { color: tokens.border } },
    axisLabel: { color: tokens.muted },
    splitLine: { lineStyle: { color: tokens.border, opacity: 0.35 } },
  };

  base.grid = {
    top: hasTitle ? 52 : 24,
    right: 20,
    bottom: (wantLegend ? 42 : 28) + (spec.xLabel && !spec.horizontal ? 22 : 0),
    left: 48,
    containLabel: true,
  };
  base.xAxis = spec.horizontal ? valAxis : catAxis;
  base.yAxis = spec.horizontal ? catAxis : valAxis;
  base.series = cartSeries.map((s) => {
    const rawSt = s.type || type;
    const isArea = rawSt === 'area' || Boolean(s.area) || Boolean(spec.area);
    const st = rawSt === 'area' ? 'line' : rawSt;
    const entry = {
      name: s.name || '',
      type: st,
      data: Array.isArray(s.data) ? s.data : [],
    };
    if (st === 'line' && (s.smooth || spec.smooth)) entry.smooth = true;
    if (st === 'line' && isArea) entry.areaStyle = { opacity: 0.22 };
    if (s.stack) entry.stack = s.stack;
    else if (spec.stacked) entry.stack = 'total';
    if (s.color) entry.itemStyle = { color: s.color };
    return entry;
  });

  return spec.rawOption ? deepMerge(base, spec.rawOption) : base;
}

const instances = new WeakMap();

/** Hydrate every `.ui-chart[data-chart]` element inside `root` with Apache ECharts. */
export function renderCharts(root) {
  if (!root) return;
  for (const el of root.querySelectorAll('.ui-chart[data-chart]')) {
    const prev = instances.get(el);
    if (prev) {
      prev.ro.disconnect();
      prev.chart.dispose();
      instances.delete(el);
    }
    let spec;
    try {
      spec = JSON.parse(el.getAttribute('data-chart') || '{}');
    } catch {
      el.textContent = 'Chart error: invalid chart data';
      continue;
    }
    const renderer = el.getAttribute('data-chart-renderer') === 'canvas' ? 'canvas' : 'svg';
    const chart = echarts.init(el, null, { renderer });
    const tokens = themeTokens();
    try {
      chart.setOption(buildOption(spec, tokens));
    } catch (err) {
      chart.dispose();
      el.textContent = `Chart error: ${err?.message || err}`;
      continue;
    }
    const ro = new ResizeObserver(() => {
      if (!el.isConnected) {
        ro.disconnect();
        chart.dispose();
        instances.delete(el);
        return;
      }
      chart.resize();
    });
    ro.observe(el);
    instances.set(el, { chart, ro });
  }
}

/** A chart as a picture: SVG text, as `renderCharts` draws it now, that needs nothing to show. Throws what is wrong with it. */
export function chartPicture(el, width, height) {
  const chart = echarts.init(null, null, { renderer: 'svg', ssr: true, width, height });
  try {
    chart.setOption({ ...buildOption(JSON.parse(el.getAttribute('data-chart') || '{}'), themeTokens()), animation: false });
    return chart.renderToSVGString();
  } finally {
    chart.dispose();
  }
}
