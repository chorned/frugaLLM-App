import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import { useAppEvents } from '../useAppEvents';
import { initialNodes, AppNode } from '../../constants/canvas';

type EventCallback = (event: { payload: any }) => void;
const listeners: Record<string, EventCallback[]> = {};

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn((eventName: string, cb: EventCallback) => {
    if (!listeners[eventName]) listeners[eventName] = [];
    listeners[eventName].push(cb);
    return Promise.resolve(() => {
      listeners[eventName] = (listeners[eventName] || []).filter((fn) => fn !== cb);
    });
  }),
}));

vi.mock('../../services/tauri', () => ({
  getActiveServices: vi.fn().mockResolvedValue([]),
  getFrugallmConfig: vi.fn().mockResolvedValue({ port: 61721 }),
  getRoutingChain: vi.fn().mockResolvedValue([]),
}));

function emitMockEvent(eventName: string, payload: any) {
  for (const cb of listeners[eventName] || []) {
    cb({ payload });
  }
}

describe('useAppEvents optimization & resilience', () => {
  beforeEach(() => {
    for (const key of Object.keys(listeners)) {
      delete listeners[key];
    }
    Object.defineProperty(document, 'hidden', {
      configurable: true,
      get: () => false,
    });
  });

  afterEach(() => {
    vi.clearAllMocks();
  });

  it('preserves exact nodes array reference across unchanged 1Hz telemetry & provider_status ticks', async () => {
    let currentNodes: AppNode[] = initialNodes.map((n) => ({ ...n, data: { ...n.data } }));
    const setNodes = vi.fn((updater: React.SetStateAction<AppNode[]>) => {
      currentNodes = typeof updater === 'function' ? updater(currentNodes) : updater;
    });
    const setHardwareProfile = vi.fn();
    const setLatestTelemetry = vi.fn();
    const memoryRef = {
      current: {
        detectedVramGb: 8,
        setLatestTelemetry: vi.fn(),
        setHardwareProfile: vi.fn(),
        setDetectedVramGb: vi.fn(),
        setActiveModelName: vi.fn(),
      },
    };

    renderHook(() =>
      useAppEvents({
        memoryRef: memoryRef as any,
        setLatestTelemetry,
        setHardwareProfile,
        setIsOllamaInstalled: vi.fn(),
        setNodes,
        handleProxyActivityEvent: vi.fn(),
        setExitServices: vi.fn(),
        setShowExitModal: vi.fn(),
        setActiveProcesses: vi.fn(),
        cleanupProxyIndicator: vi.fn(),
        setFrugalConfig: vi.fn(),
        setPortConflict: vi.fn(),
      })
    );

    // Allow async setupTelemetryListener() to register
    await act(async () => {
      await Promise.resolve();
    });

    const hwProfile = {
      is_unified: false,
      dedicated_vram: 16 * 1024 * 1024 * 1024,
      system_ram: 32 * 1024 * 1024 * 1024,
      execution_ceiling: 16 * 1024 * 1024 * 1024,
      os_architecture: 'macos-x86_64',
    };

    // First telemetry tick transitions node-ollama -> 'active'
    act(() => {
      emitMockEvent('telemetry_update', {
        ollama: { status: 'active', model_name: 'gemma4:12b' },
        hardware: { vram_total: 16 * 1024 * 1024 * 1024 },
        hardware_profile: { ...hwProfile },
      });
    });

    const refAfterFirstTick = currentNodes;
    expect(refAfterFirstTick.find((n) => n.id === 'node-ollama')?.data.status).toBe('active');
    expect(setHardwareProfile).toHaveBeenCalledTimes(1);

    // Second telemetry tick with identical status and structurally equal hardware_profile
    act(() => {
      emitMockEvent('telemetry_update', {
        ollama: { status: 'active', model_name: 'gemma4:12b' },
        hardware: { vram_total: 16 * 1024 * 1024 * 1024 },
        hardware_profile: { ...hwProfile },
      });
    });

    expect(currentNodes).toBe(refAfterFirstTick);
    expect(setHardwareProfile).toHaveBeenCalledTimes(1);

    // Provider status update: first updates, repeated identical status preserves array reference
    act(() => {
      emitMockEvent('provider_status', { provider: 'google', status: '200 OK' });
    });
    const refAfterProvider = currentNodes;
    expect(refAfterProvider.find((n) => n.id === 'node-google')?.data.lastStatus).toBe('200 OK');

    act(() => {
      emitMockEvent('provider_status', { provider: 'google', status: '200 OK' });
    });
    expect(currentNodes).toBe(refAfterProvider);
  });

  it('buffers unchanged telemetry while document.hidden is true and flushes on visibilitychange', async () => {
    let isHidden = true;
    Object.defineProperty(document, 'hidden', {
      configurable: true,
      get: () => isHidden,
    });

    const setLatestTelemetry = vi.fn();
    const memoryRef = {
      current: {
        detectedVramGb: 8,
        setLatestTelemetry: vi.fn(),
        setHardwareProfile: vi.fn(),
        setDetectedVramGb: vi.fn(),
        setActiveModelName: vi.fn(),
      },
    };

    renderHook(() =>
      useAppEvents({
        memoryRef: memoryRef as any,
        setLatestTelemetry,
        setHardwareProfile: vi.fn(),
        setIsOllamaInstalled: vi.fn(),
        setNodes: vi.fn(),
        handleProxyActivityEvent: vi.fn(),
        setExitServices: vi.fn(),
        setShowExitModal: vi.fn(),
        setActiveProcesses: vi.fn(),
        cleanupProxyIndicator: vi.fn(),
        setFrugalConfig: vi.fn(),
        setPortConflict: vi.fn(),
      })
    );

    await act(async () => {
      await Promise.resolve();
    });

    // Initial tick establishes status ('idle') even if hidden
    act(() => {
      emitMockEvent('telemetry_update', {
        ollama: { status: 'idle', model_name: 'gemma4:e2b' },
        hardware: { cpu_utilization: 10 },
      });
    });
    expect(setLatestTelemetry).toHaveBeenCalledTimes(1);

    // Subsequent unchanged status ticks while hidden must NOT wake setLatestTelemetry
    const latestPayload = {
      ollama: { status: 'idle', model_name: 'gemma4:e2b' },
      hardware: { cpu_utilization: 42 },
    };
    act(() => {
      emitMockEvent('telemetry_update', latestPayload);
    });
    expect(setLatestTelemetry).toHaveBeenCalledTimes(1);

    // Becoming visible flushes buffered payload immediately
    isHidden = false;
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    expect(setLatestTelemetry).toHaveBeenCalledTimes(2);
    expect(setLatestTelemetry).toHaveBeenLastCalledWith(latestPayload);
  });

  it('handles hostile / null / malformed event payloads gracefully without throwing', async () => {
    const memoryRef = {
      current: {
        detectedVramGb: 8,
        setLatestTelemetry: vi.fn(),
        setHardwareProfile: vi.fn(),
        setDetectedVramGb: vi.fn(),
        setActiveModelName: vi.fn(),
      },
    };

    renderHook(() =>
      useAppEvents({
        memoryRef: memoryRef as any,
        setLatestTelemetry: vi.fn(),
        setHardwareProfile: vi.fn(),
        setIsOllamaInstalled: vi.fn(),
        setNodes: vi.fn(),
        handleProxyActivityEvent: vi.fn(),
        setExitServices: vi.fn(),
        setShowExitModal: vi.fn(),
        setActiveProcesses: vi.fn(),
        cleanupProxyIndicator: vi.fn(),
        setFrugalConfig: vi.fn(),
        setPortConflict: vi.fn(),
      })
    );

    await act(async () => {
      await Promise.resolve();
    });

    expect(() => {
      act(() => {
        emitMockEvent('telemetry_update', null);
        emitMockEvent('telemetry_update', {});
        emitMockEvent('telemetry_update', { ollama: null, hardware: null, hardware_profile: null });
        emitMockEvent('provider_status', null);
        emitMockEvent('provider_status', {});
      });
    }).not.toThrow();
  });
});
