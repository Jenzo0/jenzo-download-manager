import { expect, it } from "vitest";
import { memoryHint } from "./capacity";

it("uses a single GPU, preserves uncertainty and considers context", () => {
  const hw = { ram: null, gpus: [1, 2].map(() => ({ name: "GPU", bytes: 4 * 1024 ** 3 })) };
  expect(memoryHint(hw, 5 * 1024 ** 3)).toContain("fit uncertain");
  expect(memoryHint(hw, 1024 ** 3)).toContain("GPU likely");
  expect(memoryHint(hw, 1024 ** 3)).toContain("8192 tokens");
  expect(memoryHint(undefined, 512)).toBeUndefined();
});
