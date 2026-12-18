import { describe, expect, it } from "vitest";
import { recipeErrors, recipeApplyBlockReason, copyRecipeStations, skuValidationError } from "./recipe";
import type { Recipe, RecipePoint, RecipeStation } from "./recipe";

const emptyPoint = (): RecipePoint => ({
  posLinear: null, posPressFixed: null, posForce: null, load: null, bend: null, bendMin: null, bendMax: null,
});

const unset = (): RecipeStation => ({ enabled: null, numPoints: null, maxRot: null,
  settleTime: null, loadTol: null, bendTol: null, points: Array.from({ length: 10 }, emptyPoint) });
const valid = (): Recipe => ({ id: 1, customer: "TM", sku: "MH1253R", recipeRev: 0,
  updatedAt: "2026-01-01T00:00:00Z", configured: false, clubType: 1, clubLengthMm: 1000, stations: {
    butt: { ...unset(), enabled: 1, numPoints: 4, maxRot: 0, settleTime: 0, loadTol: 0, bendTol: 0,
      points: Array.from({ length: 10 }, (_, i) => i < 1 || i > 4 ? emptyPoint() : {
        posLinear: 0, posPressFixed: 0, posForce: 0, load: 100, bend: 1, bendMin: 0, bendMax: 0,
      }) }, tip: { ...unset(), enabled: 1, numPoints: 1, maxRot: 0, settleTime: 0, loadTol: 0, bendTol: 0,
      points: Array.from({ length: 10 }, (_, i) => i !== 1 ? emptyPoint() : {
        posLinear: 0, posPressFixed: 0, posForce: 0, load: 100, bend: 1, bendMin: 0, bendMax: 0,
      }) },
  } });

describe("recipe catalog and copying", () => {
  it("copies all station values while retaining the target identity and revision", () => {
    const target = { ...valid(), id: 2, sku: "TARGET", customer: "Khách hàng mới", recipeRev: 7 };
    const source = { ...valid(), configured: true, recipeRev: 3 };
    source.stations.butt.points[9] = { posLinear: 9, posPressFixed: 8, posForce: 7, load: 6, bend: 5, bendMin: 4, bendMax: 3 };
    source.stations.tip.enabled = 0;
    const original = structuredClone(target);
    const copy = copyRecipeStations(target, source);
    expect(copy).toEqual({ ...target, stations: source.stations });
    expect(target).toEqual(original);
    copy.stations.butt.points[9].load = 999;
    expect(source.stations.butt.points[9].load).toBe(6);
    expect(copy.stations.tip.points).toHaveLength(10);
    expect(copy.recipeRev).toBe(7);
  });

  it("does not manufacture station differences or accept an unconfigured/self source", () => {
    const target = valid();
    const source = { ...valid(), sku: "SOURCE", configured: true };
    expect(copyRecipeStations(target, source).stations).toEqual(target.stations);
    expect(() => copyRecipeStations(target, { ...source, configured: false })).toThrow();
    expect(() => copyRecipeStations(target, { ...source, sku: target.sku })).toThrow();
  });

  it("keeps the existing PLC ASCII and 20-byte SKU boundary", () => {
    expect(skuValidationError("A".repeat(20))).toBeNull();
    for (const sku of ["", "  ", "A".repeat(21), "MÃ-HÀNG", "SKU\0"]) expect(skuValidationError(sku)).not.toBeNull();
  });
});

describe("recipe validation and editing", () => {
  it("uses fixed TIP/BUTT measurement indexes regardless of legacy NumPoints", () => {
    const r = valid();
    r.stations.butt.numPoints = 1;
    r.stations.tip.numPoints = 10;
    expect(recipeErrors(r)).toEqual([]);
    r.stations.butt.points[3] = emptyPoint();
    expect(recipeErrors(r).length).toBeGreaterThan(0);
  });
  it("requires all measured parameters without filling defaults", () => {
    const r = valid();
    expect(recipeErrors(r)).toEqual([]);
    r.stations.butt = unset();
    const original = JSON.stringify(r);
    expect(recipeErrors(r).length).toBeGreaterThan(0);
    expect(JSON.stringify(r)).toBe(original);
    r.stations.butt = valid().stations.butt;
    expect(recipeErrors(r)).toEqual([]);
  });

  it("supports all ten indexes and preserves unused values when changing NumPoints or Enable", () => {
    const r = valid();
    for (const name of ["butt", "tip"] as const) {
      r.stations[name].numPoints = 10;
      r.stations[name].points = Array.from({ length: 10 }, (_, i) => ({ posLinear: i,
        posPressFixed: i + 10, posForce: i + 20, load: i + 30, bend: i + 40, bendMin: i, bendMax: i + 50 }));
    }
    const original = JSON.stringify(r);
    expect(recipeErrors(r)).toEqual([]);
    expect(JSON.stringify(r)).toBe(original);
    r.stations.butt.points[9].load = null;
    expect(recipeErrors(r)).toEqual([]);
    r.stations.butt.numPoints = 9;
    expect(recipeErrors(r)).toEqual([]);
    expect(r.stations.butt.points[9].bend).toBe(49);
    r.stations.butt.enabled = 0;
    expect(recipeErrors(r)).toEqual([]);
    expect(r.stations.butt.points[9].bend).toBe(49);
  });

  it("accepts BendMin/BendMax independently while retaining REAL and other parameter validation", () => {
    for (const [min, max] of [[2700, 140], [0, 0], [10, 10]]) {
      const r = valid();
      r.stations.butt.points[1].bendMin = min;
      r.stations.butt.points[1].bendMax = max;
      expect(recipeErrors(r)).toEqual([]);
    }
    for (const v of [NaN, Infinity, 1e40]) {
      const r = valid(); r.stations.butt.points[1].bendMin = v;
      expect(recipeErrors(r).length).toBeGreaterThan(0);
    }
    const r = valid(); r.stations.butt.points[0].posLinear = -100000;
    expect(recipeErrors(r).length).toBeGreaterThan(0);
    r.stations.butt.points[0].posLinear = null;
    r.stations.butt.points[1].posForce = null;
    expect(recipeErrors(r).length).toBeGreaterThan(0);
  });

  it("checks current club fields, SKU ASCII and both station tabs", () => {
    for (const [clubType, clubLengthMm] of [[0, 1000], [3, 1000], [1, 0], [1, 32768], [1, 1.5]]) {
      const r = valid(); r.clubType = clubType; r.clubLengthMm = clubLengthMm;
      expect(recipeErrors(r).length).toBeGreaterThan(0);
    }
    for (const sku of ["", " ", "MÃ", "A".repeat(21), "A\0B"]) {
      const r = valid(); r.sku = sku;
      expect(recipeErrors(r).length).toBeGreaterThan(0);
    }
    const r = valid(); r.stations.tip.points[1].bendMax = NaN;
    expect(recipeErrors(r).some(e => e.startsWith("BUTT:"))).toBe(true);
  });
});

describe("recipe PLC transfer", () => {
  const saved = () => ({ ...valid(), configured: true, recipeRev: 1 });

  it("gates the UI on saved data and connections; backend checks M401 directly", () => {
    const r = saved();
    expect(recipeApplyBlockReason(r, false, true, true, false)).toBeNull();
    for (const [dirty, db, plc, busy] of [[true, true, true, false], [false, false, true, false],
      [false, true, false, false], [false, true, true, true]]) {
      expect(recipeApplyBlockReason(r, dirty, db, plc, busy)).not.toBeNull();
    }
    expect(recipeApplyBlockReason(valid(), false, true, true, false)).not.toBeNull();
    const incomplete = saved(); incomplete.stations.butt.points[1].bendMin = null;
    expect(recipeApplyBlockReason(incomplete, false, true, true, false)).not.toBeNull();
  });
});
