import { useEffect } from 'react';
import { listen } from '@tauri-apps/api/event';
import { getActiveServices, getFrugallmConfig, getRoutingChain } from '../services/tauri';
import { ProxyActivityPayload } from './useProxyActivityIndicator';
import { AppNode } from '../constants/canvas';

interface UseAppEventsProps {
  memoryRef: React.MutableRefObject<any>;
  setLatestTelemetry: (t: any) => void;
  setHardwareProfile: (p: any) => void;
  setIsOllamaInstalled: (v: boolean) => void;
  setNodes: React.Dispatch<React.SetStateAction<AppNode[]>>;
  handleProxyActivityEvent: (payload: ProxyActivityPayload) => void;
  setExitServices: (svcs: string[]) => void;
  setShowExitModal: (show: boolean) => void;
  setActiveProcesses: React.Dispatch<React.SetStateAction<Record<string, boolean>>>;
  cleanupProxyIndicator: () => void;
  setFrugalConfig: (conf: any) => void;
  setPortConflict: (conflict: any) => void;
  setDaemonError?: (err: string | null) => void;
  setRoutingChain?: (chain: any[]) => void;
}

function isSameHardwareProfile(a: any, b: any): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    a.is_unified === b.is_unified &&
    a.dedicated_vram === b.dedicated_vram &&
    a.system_ram === b.system_ram &&
    a.execution_ceiling === b.execution_ceiling &&
    a.os_architecture === b.os_architecture
  );
}

export function useAppEvents({
  memoryRef,
  setLatestTelemetry,
  setHardwareProfile,
  setIsOllamaInstalled,
  setNodes,
  handleProxyActivityEvent,
  setExitServices,
  setShowExitModal,
  setActiveProcesses,
  cleanupProxyIndicator,
  setFrugalConfig,
  setPortConflict,
  setDaemonError,
  setRoutingChain,
}: UseAppEventsProps) {
  useEffect(() => {
    let disposed = false;
    const cleanups: (() => void)[] = [];
    let lastHardwareProfile: any = null;
    let lastOllamaStatus: string | undefined;
    let lastOllamaModel: string | undefined;
    let bufferedHiddenTelemetry: any = null;

    const registerListener = (promise: Promise<() => void>) => {
      promise.then(unlisten => {
        if (disposed) {
          unlisten();
        } else {
          cleanups.push(unlisten);
        }
      }).catch(console.error);
    };

    const applyTelemetryState = (payload: any) => {
      setLatestTelemetry(payload);
      if (payload) {
        memoryRef.current.setLatestTelemetry(payload);
        if (payload.hardware_profile && !isSameHardwareProfile(lastHardwareProfile, payload.hardware_profile)) {
          lastHardwareProfile = payload.hardware_profile;
          setHardwareProfile(payload.hardware_profile);
          memoryRef.current.setHardwareProfile(payload.hardware_profile);
        }
        if (payload.hardware?.vram_total) {
          const roundedGb = Math.round(payload.hardware.vram_total / 1024 / 1024 / 1024);
          if (memoryRef.current.detectedVramGb !== roundedGb) {
            memoryRef.current.setDetectedVramGb(roundedGb);
          }
        }
      }
    };

    const handleVisibilityChange = () => {
      if (typeof document !== 'undefined' && !document.hidden && bufferedHiddenTelemetry) {
        const pending = bufferedHiddenTelemetry;
        bufferedHiddenTelemetry = null;
        applyTelemetryState(pending);
      }
    };

    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', handleVisibilityChange);
      cleanups.push(() => document.removeEventListener('visibilitychange', handleVisibilityChange));
    }

    const setupTelemetryListener = async () => {
      let unlisten = await listen<any>('telemetry_update', (event) => {
        const payload = event.payload;
        const status = payload?.ollama?.status;
        const modelName = payload?.ollama?.model_name;
        const statusOrModelChanged = status !== lastOllamaStatus || modelName !== lastOllamaModel;
        lastOllamaStatus = status;
        lastOllamaModel = modelName;

        const isHidden = typeof document !== 'undefined' && document.hidden === true;
        if (isHidden && !statusOrModelChanged) {
          bufferedHiddenTelemetry = payload;
        } else {
          bufferedHiddenTelemetry = null;
          applyTelemetryState(payload);
        }

        if (status === 'active' || status === 'idle') {
          setIsOllamaInstalled(true);
          setNodes(nds =>
            nds.some(n => n.id === 'node-ollama' && n.data.status !== 'active')
              ? nds.map(n => n.id === 'node-ollama' && n.data.status !== 'active' ? { ...n, data: { ...n.data, status: 'active' } } : n)
              : nds
          );
          if (modelName) {
            memoryRef.current.setActiveModelName(modelName);
          }
        } else if (status === 'offline') {
          setNodes(nds =>
            nds.some(n => n.id === 'node-ollama' && n.data.status !== 'needs_activation')
              ? nds.map(n => n.id === 'node-ollama' && n.data.status !== 'needs_activation' ? { ...n, data: { ...n.data, status: 'needs_activation' } } : n)
              : nds
          );
        }
      });
      return unlisten;
    };

    registerListener(setupTelemetryListener());

    registerListener(listen<ProxyActivityPayload>('proxy_activity', (event) => {
      handleProxyActivityEvent(event.payload);
    }));

    const handleExitRequest = async () => {
      try {
        const svcs = await getActiveServices();
        setExitServices(svcs && svcs.length > 0 ? svcs : ['Hermes Service']);
      } catch {
        setExitServices(['Hermes Service']);
      }
      setShowExitModal(true);
    };

    registerListener(listen('request_exit_confirmation', handleExitRequest));
    window.addEventListener('request_exit_confirmation', handleExitRequest);
    cleanups.push(() => window.removeEventListener('request_exit_confirmation', handleExitRequest));

    registerListener(listen<{ service: string }>('service_exit', (event) => {
      const svc = event.payload?.service;
      if (svc) {
        setActiveProcesses(prev => ({
          ...prev,
          [svc]: false,
          [`run-${svc}`]: false,
          [svc.replace('hermes-', 'run-hermes-')]: false,
          ...(svc === 'hermes-gateway' || svc === 'gateway' ? { 'run-hermes-gateway': false, 'run-hermes-desktop': false, 'hermes-gateway': false } : {}),
          ...(svc === 'hermes-dashboard' || svc === 'dashboard' ? { 'run-hermes-web': false, 'hermes-dashboard': false } : {}),
        }));
      }
    }));

    registerListener(listen('frugallm_config_updated', () => {
      getFrugallmConfig().then((conf: any) => setFrugalConfig(conf)).catch(console.error);
      getRoutingChain().then((chain: any) => {
        if (Array.isArray(chain)) setRoutingChain?.(chain);
      }).catch(console.error);
    }));

    registerListener(listen('routing_chain_updated', (event: any) => {
      if (Array.isArray(event.payload)) {
        setRoutingChain?.(event.payload);
      }
    }));

    registerListener(listen('frugallm_port_error', (event: any) => {
      const port = event.payload;
      const numericPort = typeof port === 'number' ? port : parseInt(port, 10);
      setPortConflict({
        port: numericPort || 61721,
        message: `Close the service currently using port [${numericPort || 61721}] and restart the app.`,
        showBanner: true,
      });
    }));

    registerListener(listen('frugallm_server_status', (event: any) => {
      const statusObj = event.payload;
      if (statusObj?.status === 'PortConflict') {
        setPortConflict({
          port: statusObj.data?.port || 61721,
          message: statusObj.data?.message || `Close the service currently using port [${statusObj.data?.port || 61721}] and restart the app.`,
          showBanner: true,
        });
      } else if (statusObj?.status === 'Running') {
        setPortConflict(null);
        setDaemonError?.(null);
      } else if (statusObj?.status === 'Error') {
        setDaemonError?.(statusObj.data?.message || 'Daemon failure');
      }
    }));

    registerListener(listen('daemon_error', (event: any) => {
      const msg = typeof event.payload === 'string' ? event.payload : event.payload?.message || 'Daemon failure';
      setDaemonError?.(msg);
    }));

    registerListener(listen('provider_status', (event: any) => {
      const { provider, status } = event.payload || {};
      if (!provider) return;
      const targetId = `node-${provider}`;
      setNodes(nds =>
        nds.some(n => n.id === targetId && n.data.lastStatus !== status)
          ? nds.map(n => n.id === targetId ? { ...n, data: { ...n.data, lastStatus: status } } : n)
          : nds
      );
    }));

    registerListener(listen('ollama_uninstalled', () => {
      setIsOllamaInstalled(false);
      setNodes(nds =>
        nds.some(n => n.id === 'node-ollama' && n.data.status !== 'ready')
          ? nds.map(n => n.id === 'node-ollama' ? { ...n, data: { ...n.data, status: 'ready' } } : n)
          : nds
      );
    }));

    return () => {
      disposed = true;
      cleanups.forEach(unlisten => {
        try { unlisten(); } catch (e) { console.error(e); }
      });
      cleanupProxyIndicator();
    };
  }, [memoryRef, setLatestTelemetry, setHardwareProfile, setIsOllamaInstalled, setNodes, handleProxyActivityEvent, setExitServices, setShowExitModal, setActiveProcesses, cleanupProxyIndicator, setFrugalConfig, setPortConflict, setDaemonError, setRoutingChain]);
}
