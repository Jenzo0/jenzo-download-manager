import { formatBytes } from "./format";

export interface Hardware {
  ram: number | null;
  gpus: { name: string; bytes: number }[];
}

/** Size already reflects the chosen quantization. KV cache varies by model architecture. */
export function memoryHint(hw: Hardware | undefined, size: number) {
  if (!hw || !size) return undefined;
  const gpu = [...hw.gpus].sort((a, b) => b.bytes - a.bytes)[0];
  const device = [hw.ram && formatBytes(hw.ram) + " RAM", gpu && gpu.name + " " + formatBytes(gpu.bytes)].filter(Boolean);
  const estimates = [2048, 8192].map((ctx) => {
    const bytes = size * 1.1 + 512 * 1024 ** 2 + ctx * 128 * 1024;
    const fit = gpu && bytes <= gpu.bytes * 0.85 ? "GPU likely" : hw.ram && bytes <= hw.ram * 0.75 ? "RAM likely" : "fit uncertain";
    return ctx + " tokens ≈ " + formatBytes(bytes) + " (" + fit + ")";
  });
  return [...device, ...estimates, "Estimate only. Cache and runtime vary."].join(" · ");
}
