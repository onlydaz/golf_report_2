import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { Card, Empty, Select, Spin, Tooltip as InfoTooltip } from "antd";
import { CartesianGrid, Line, LineChart, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import type { StationSettings, StickRow } from "../lib/db";
import { PLC_LOAD_SOURCE, fmtDateTime, fmtGrams, fmtNum } from "../lib/format";
import type { StickRecord } from "../lib/plc";
import { colors, pointColors } from "../theme/tokens";
import { decidingAttempt, measuredPoints, stationPoints, stationOf, type StationKey } from "./stick";
import "./BendChart.css";

const KEYS = ["p1", "p2", "p3", "p4"] as const;
const finite = (v: number | null | undefined): v is number => v != null && Number.isFinite(v);
// Existing 260px chart minus top/bottom margins (16/8) and the 30px X axis.
const PLOT_HEIGHT = 206;

function niceStep(span: number, count = 5) {
  const raw = span / count;
  const unit = 10 ** Math.floor(Math.log10(raw));
  const fraction = raw / unit;
  return (fraction <= 1 ? 1 : fraction <= 2 ? 2 : fraction <= 5 ? 5 : 10) * unit;
}

function niceTicks(lo: number, hi: number) {
  const step = niceStep(hi - lo);
  const start = Math.ceil(lo / step);
  const end = Math.floor(hi / step);
  return Array.from({ length: Math.max(0, end - start + 1) }, (_, i) =>
    Number(((start + i) * step).toPrecision(12)));
}

function bendScale(values: (number | null | undefined)[], limits: (number | null | undefined)[]) {
  const measured = values.filter(finite).sort((a, b) => a - b);
  const validLimits = [...new Set(limits.filter(finite))];
  const all = [...measured, ...validLimits];
  const lo = all.length ? Math.min(...all) : 0;
  const hi = all.length ? Math.max(...all) : 1;
  const pad = Math.max((hi - lo) * 0.1, 5);
  // Quantized bounds reduce scale changes caused by small live fluctuations.
  const domainStep = niceStep(hi - lo + 2 * pad);
  const domain: [number, number] = [Math.floor((lo - pad) / domainStep) * domainStep,
    Math.ceil((hi + pad) / domainStep) * domainStep];
  // Trim at most 10% from each tail to find the concentration, retaining every
  // measurement (including NG outliers) in the complete domain above.
  const trim = measured.length >= 10 ? Math.floor(measured.length * 0.1) : 0;
  const coreLo = measured[trim] ?? lo;
  const coreHi = measured[measured.length - 1 - trim] ?? hi;
  const [lower, upper] = limits;
  const validBand = finite(lower) && finite(upper) && lower < upper;
  const coreSpan = Math.max(coreHi - coreLo, validBand ? (upper - lower) * 0.01 : 1);
  const coreStep = niceStep(coreSpan);
  // Focus follows the trimmed measurements, independently of the technical band.
  const focusLo = Math.max(domain[0], Math.floor((coreLo - coreSpan * 0.1) / coreStep) * coreStep);
  const focusHi = Math.min(domain[1], Math.ceil((coreHi + coreSpan * 0.1) / coreStep) * coreStep);
  let nonlinear = false;
  let knots: number[] = domain;
  let positions = [0, 1];
  if (measured.length > 0 && focusHi > focusLo
    && focusHi - focusLo < (domain[1] - domain[0]) * 0.5) {
    // Limits are separate knots even when both lie in the same sparse tail.
    const candidateKnots = [...new Set([...domain, focusLo, focusHi, ...validLimits])].sort((a, b) => a - b);
    const segments = candidateKnots.slice(1).map((end, i) => ({
      start: candidateKnots[i], end,
      focus: candidateKnots[i] >= focusLo && end <= focusHi,
      band: validBand && candidateKnots[i] >= lower && end <= upper,
    }));
    const tailCount = segments.filter(segment => !segment.focus).length;
    const weights = segments.map(segment => segment.focus
      ? 0.65 * (segment.end - segment.start) / (focusHi - focusLo)
      : 0.35 / tailCount);
    if (validBand) {
      const bandHeight = weights.reduce((sum, weight, i) => sum + (segments[i].band ? weight : 0), 0);
      const minBandHeight = 44 / PLOT_HEIGHT;
      if (bandHeight > 0 && bandHeight < minBandHeight) {
        // Borrow only from sparse regions outside the band, keeping the focus expanded.
        const spare = weights.reduce((sum, weight, i) =>
          sum + (!segments[i].focus && !segments[i].band ? weight : 0), 0);
        const extra = minBandHeight - bandHeight;
        if (spare > extra) {
          weights.forEach((weight, i) => {
            if (segments[i].band) weights[i] = weight * minBandHeight / bandHeight;
            else if (!segments[i].focus) weights[i] = weight * (spare - extra) / spare;
          });
        }
      }
    }
    const candidatePositions = [0];
    for (const weight of weights) candidatePositions.push(candidatePositions[candidatePositions.length - 1] + weight);
    const total = candidatePositions[candidatePositions.length - 1];
    const normalized = candidatePositions.map(position => position / total);
    // Both directions must be strictly increasing; never interpolate a zero-length segment.
    const valid = candidateKnots.every((value, i) => finite(value) && (i === 0 || value > candidateKnots[i - 1]))
      && normalized.every((value, i) => finite(value) && (i === 0 || value > normalized[i - 1]));
    const bandGap = validBand
      ? normalized[candidateKnots.indexOf(upper)] - normalized[candidateKnots.indexOf(lower)] : 1;
    if (valid && bandGap * PLOT_HEIGHT >= 40) {
      knots = candidateKnots;
      positions = normalized;
      nonlinear = true;
    }
  }
  const interpolate = (value: number, from: number[], to: number[]) => {
    let i = 0;
    while (i < from.length - 2 && value > from[i + 1]) i++;
    return to[i] + (value - from[i]) / (from[i + 1] - from[i]) * (to[i + 1] - to[i]);
  };
  const map = (value: number) => interpolate(value, knots, positions);
  const invert = (value: number) => interpolate(value, positions, knots);
  const candidates = nonlinear
    ? [...niceTicks(focusLo, focusHi), ...niceTicks(domain[0], domain[1])]
    : niceTicks(domain[0], domain[1]);
  // Reserve the technical limits first, then focus ticks, then sparse-region ticks.
  const ticks: number[] = [...validLimits];
  for (const value of candidates) {
    if (!ticks.some(other => Math.abs(map(value) - map(other)) * PLOT_HEIGHT < 24)) ticks.push(value);
  }
  ticks.sort((a, b) => a - b);
  return { domain, ticks, map, invert, nonlinear };
}
type Datum = { id: number; stickNo: number; receivedAt: string } & Record<(typeof KEYS)[number], number | null>;

function Dot(props: { cx?: number; cy?: number; value?: number | null; color: string; radius: number; lower?: number; upper?: number }) {
  const { cx, cy, value, color, radius, lower, upper } = props;
  if (cx == null || cy == null || !finite(value)) return <g />;
  const exceeded = (lower != null && value < lower) || (upper != null && value > upper);
  return <circle cx={cx} cy={cy} r={exceeded ? radius + 1 : radius} fill={exceeded ? colors.limit : color} />;
}

/** Bend of the deciding attempt per point, for the given sticks (newest first, as queried). */
export default function BendChart({
  rows,
  loading,
  latestRecord,
  settings,
}: {
  rows: StickRow[];
  loading: boolean;
  latestRecord?: StickRecord;
  settings?: { butt: StationSettings; tip: StationSettings };
}) {
  const [station, setStation] = useState<StationKey>("BUTT");
  const s = latestRecord ? stationOf(latestRecord, station) : undefined;
  const reference = settings?.[station === "BUTT" ? "butt" : "tip"];
  const validOrder = !finite(reference?.bendMinMm) || !finite(reference?.bendMaxMm)
    || reference.bendMinMm <= reference.bendMaxMm;
  const lower = validOrder && finite(reference?.bendMinMm) ? reference.bendMinMm : undefined;
  const upper = validOrder && finite(reference?.bendMaxMm) ? reference.bendMaxMm : undefined;
  const referenceNum = (v: number) => v.toLocaleString("vi-VN", { maximumFractionDigits: 2 });
  const limitText = lower != null && upper != null ? `${referenceNum(lower)}–${referenceNum(upper)}`
    : lower != null ? `≥ ${referenceNum(lower)}` : upper != null ? `≤ ${referenceNum(upper)}` : "Chưa cấu hình";
  // PushDist is already grams. Keep each point's deciding attempt without unit conversion.
  const loads = (s ? stationPoints(s, station) : []).map((p, i) => ({ point: i + 1, value: decidingAttempt(p)?.pushDist }))
    .filter((p): p is { point: number; value: number } => finite(p.value));
  const uniformLoad = loads.length > 0 && loads.every(p => p.value === loads[0].value);
  const loadText = !loads.length ? "—" : uniformLoad ? fmtGrams(loads[0].value)
    : `${fmtGrams(Math.min(...loads.map(p => p.value)))}–${fmtGrams(Math.max(...loads.map(p => p.value)))}`;
  const recentRows = useMemo(() => rows.slice(0, 30), [rows]);
  const pointCount = station === "BUTT" ? 4 : 1;
  const data: Datum[] = useMemo(
    () =>
      [...recentRows].reverse().map((r) => {
        const b = (station === "BUTT" ? r.buttBends : r.tipBends).map((v) => finite(v) ? v : null);
        return { id: r.id, stickNo: r.stickNo, receivedAt: r.receivedAt, p1: b[0], p2: station === "BUTT" ? b[1] : null, p3: station === "BUTT" ? b[2] : null, p4: station === "BUTT" ? b[3] : null };
      }),
    [recentRows, station],
  );
  const keys = KEYS.slice(0, pointCount);
  const dense = data.length > 15;
  const hasData = data.some((d) => keys.some((k) => finite(d[k])));
  const scrollRef = useRef<HTMLDivElement>(null);
  const lastScrolledRecord = useRef<number | undefined>(undefined);
  const newestId = data[data.length - 1]?.id;
  useLayoutEffect(() => {
    if (!hasData || newestId == null || !scrollRef.current) return;
    if (lastScrolledRecord.current === newestId) return;
    scrollRef.current.scrollLeft = scrollRef.current.scrollWidth - scrollRef.current.clientWidth;
    lastScrolledRecord.current = newestId;
  }, [newestId, hasData]);
  const scale = bendScale(data.flatMap((d) => keys.map((k) => d[k])), [lower, upper]);
  // Only chart coordinates are mapped; raw values remain available to dots and tooltips.
  const chartData = data.map(d => ({ ...d, raw: d,
    ...Object.fromEntries(keys.map(k => [k, d[k] == null ? null : scale.map(d[k])])),
  }));
  const axisTicks = scale.ticks.map(value => ({ value, y: 16 + (1 - scale.map(value)) * PLOT_HEIGHT, labelY: 0 }))
    .sort((a, b) => a.y - b.y);
  // Usually ticks already have 24px clearance. Keep both limit values readable
  // even when a linear fallback places them closer; leaders retain exact positions.
  axisTicks.forEach((tick, i) => {
    tick.labelY = Math.max(tick.y, i === 0 ? 16 : axisTicks[i - 1].labelY + 18);
  });
  for (let i = axisTicks.length - 1; i >= 0; i--) {
    axisTicks[i].labelY = Math.min(axisTicks[i].labelY,
      i === axisTicks.length - 1 ? 16 + PLOT_HEIGHT : axisTicks[i + 1].labelY - 18);
  }

  return (
    <Card
      className="section-card bend-card"
      title="Độ cong thực tế · 30 gậy gần nhất"
      extra={
        <Select
          aria-label="Trạm biểu đồ độ cong"
          value={station}
          onChange={setStation}
          options={[
            { value: "BUTT", label: "Trạm BUTT" },
            { value: "TIP", label: "Trạm TIP" },
          ]}
        />
      }
    >
      <div className="bend-settings">
        <span aria-label="Lực đo cài đặt (g)" title={PLC_LOAD_SOURCE}><span className="bend-setting-title">Lực đo cài đặt</span>
          <span className="bend-setting-unit">(g)</span><b>{fmtGrams(s?.load)}</b></span>
        <span aria-label="Lực đo thực tế (g)"><span className="bend-setting-title">Lực đo thực tế</span>
          <span className="bend-setting-unit">(g)</span><InfoTooltip title={!uniformLoad && loads.length
          ? loads.map(p => <div key={p.point}>P{p.point}: {fmtGrams(p.value)} g</div>) : undefined}>
          <b>{loadText}</b>
        </InfoTooltip></span>
        <span aria-label="Giới hạn độ cong (mm)" title="Giới hạn tham chiếu từ config.toml"><span className="bend-setting-title">Giới hạn độ cong</span>
          <span className="bend-setting-unit">(mm)</span><b>{limitText}</b></span>
        <span aria-label="Vị trí điểm đo (mm)" title="Vị trí thực tế từ kết quả đo PLC"><span className="bend-setting-title">Vị trí điểm đo</span>
          <span className="bend-setting-unit">(mm)</span><b>{s && measuredPoints(s, station).length
          ? measuredPoints(s, station).map(p => finite(p.position) ? referenceNum(p.position) : "—").join(" · ") : "—"}</b></span>
      </div>
      <div className="bend-legend">
        {keys.map((k, i) => (
          <span key={k}>
            <i style={{ background: pointColors[i] }} />
            Điểm {i + 1}
          </span>
        ))}
        <span title="Cảnh báo hiển thị theo giới hạn config.toml; không thay đổi kết quả OK/NG của PLC.">
          <i className="bend-exceeded-dot" />Vượt giới hạn (NG)
        </span>
      </div>
      <Spin spinning={loading}>
        {hasData || lower != null || upper != null ? (
          <div className="bend-chart-frame">
          <svg className="bend-fixed-y" width={76} height={260} aria-label="Trục Y độ cong (mm)">
            <line x1={76} x2={76} y1={16} y2={16 + PLOT_HEIGHT} stroke="#666" />
            {axisTicks.map(tick => <g key={tick.value}>
              <line x1={70} x2={76} y1={tick.y} y2={tick.y} stroke="#666" />
              {Math.abs(tick.labelY - tick.y) > 1 &&
                <line x1={66} x2={70} y1={tick.labelY} y2={tick.y} stroke="#666" />}
              <text x={66} y={tick.labelY} textAnchor="end" dominantBaseline="central" fontSize={12} fill="#666">
                {referenceNum(tick.value)}
              </text>
            </g>)}
            <text transform={`translate(16 ${16 + PLOT_HEIGHT / 2}) rotate(-90)`} textAnchor="middle" fontSize={12} fill="#666" pointerEvents="auto">
              {scale.nonlinear && <title>Trục Y sử dụng tỷ lệ phi tuyến; giá trị độ cong hiển thị theo mm thực tế.</title>}
              Độ cong (mm)
            </text>
          </svg>
          <div className="bend-chart-scroll" ref={scrollRef}>
          <div className="bend-chart" style={{ minWidth: Math.max(0, data.length - 1) * 34 + 100 }}>
            <ResponsiveContainer width="100%" height="100%">
              <LineChart data={chartData} margin={{ top: 16, right: 12, bottom: 8, left: 12 }}>
                <CartesianGrid strokeDasharray="3 3" stroke="#edf2f7" />
                <XAxis dataKey="id" interval={0} padding={{ left: 12, right: 12 }}
                  tick={{ fontSize: 12 }} angle={0} textAnchor="middle"
                  height={30} tickMargin={8}
                  tickFormatter={(id) => `#${data.find((d) => d.id === id)?.stickNo ?? ""}`} />
                <YAxis
                  width={64}
                  domain={[0, 1]}
                  ticks={scale.ticks.map(scale.map)}
                  allowDataOverflow
                  tick={false}
                  tickLine={false}
                  axisLine={false}
                />
                {lower != null && <ReferenceLine y={scale.map(lower)} stroke={colors.limit} strokeDasharray="5 4"
                  label={{ value: `Giới hạn ${referenceNum(lower)}`, position: "insideBottomRight", fill: colors.limit, fontSize: 12 }} />}
                {upper != null && <ReferenceLine y={scale.map(upper)} stroke={colors.limit} strokeDasharray="5 4"
                  label={{ value: `Giới hạn ${referenceNum(upper)}`, position: "insideTopRight", fill: colors.limit, fontSize: 12 }} />}
                <Tooltip
                  content={({ active, label }) => {
                    const d = data.find((x) => x.id === Number(label));
                    if (!active || !d) return null;
                    return (
                      <div className="bend-tooltip">
                        <strong>{station} · Gậy {d.stickNo}</strong>
                        <div>{fmtDateTime(d.receivedAt)}</div>
                        {keys.map((k, i) => (
                          <div key={k} style={{ color: pointColors[i] }}>
                            P{i + 1}: {d[k] == null ? "—" : `${fmtNum(d[k])} mm`}
                          </div>
                        ))}
                      </div>
                    );
                  }}
                />
                {keys.map((k, i) => {
                  const dot = (p: { cx?: number; cy?: number; value?: number | null; index?: number; payload?: { raw: Datum } }) => (
                    <Dot key={`${k}-${p.index}`} {...p} value={p.payload?.raw[k]} color={pointColors[i]} radius={dense ? 3 : 4} lower={lower} upper={upper} />
                  );
                  return (
                    <Line key={k} type="linear" dataKey={k} name={`Điểm ${i + 1}`} stroke={pointColors[i]} strokeWidth={2.5}
                      connectNulls={false} dot={dot} activeDot={dot} isAnimationActive={false} />
                  );
                })}
              </LineChart>
            </ResponsiveContainer>
          </div>
          </div>
          </div>
        ) : (
          <div className="bend-empty">
            <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={`Chưa có dữ liệu độ cong đã lưu cho trạm ${station}`} />
          </div>
        )}
      </Spin>
      <div className="bend-axis">
        <span>Gậy cũ hơn</span>
        <span>Thứ tự gậy →</span>
        <span>Gậy mới nhất</span>
      </div>
    </Card>
  );
}
