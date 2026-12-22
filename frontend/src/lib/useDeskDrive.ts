import { useEffect, useState } from "react";
import { deskDrive, onDeskDriveChange, onDeskDriveFailure } from "@/lib/browser-client";
import type { DeskDriveAction, DeskDriveSession } from "@type/browser";

export function useDeskDrive() {
  const [session,setSession] = useState<DeskDriveSession>({state:"idle",id:0});
  const [error,setError] = useState("");
  useEffect(() => {
    let disposed = false, revision = 0;
    const refresh = async () => {
      const request = ++revision;
      const snapshot = await deskDrive("status");
      if (!disposed && request === revision) setSession(snapshot);
    };
    const subscriptions = [onDeskDriveChange(() => void refresh().catch(() => {})),onDeskDriveFailure(setError)];
    void Promise.all(subscriptions).then(refresh).catch(() => {});
    return () => {
      disposed = true;
      for (const subscription of subscriptions) void subscription.then(off => off()).catch(() => {});
    };
  },[]);
  async function send(action: DeskDriveAction, value?: string) {
    setError("");
    try { await deskDrive(action,session.id,value); }
    catch (reason) { setError(String(reason)); }
  }
  return {session,send,error:error || session.error};
}
export function useInputLevels() {
  const [levels, setLevels] = useState<Record<string, number> | null>(null);
  useEffect(() => {
    let stopped = false;
    let timer: number;
    async function sample() {
      const next = document.hidden ? null : await deskDrive("inputLevels").catch(() => ({}));
      if (stopped) return;
      setLevels(next);
      timer = window.setTimeout(sample, next && Object.keys(next).length ? 75 : 800);
    }
    void sample();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, []);
  return levels;
}

export function useMicrophones() {
  const [devices,setDevices] = useState<[string,string][]>([]);
  useEffect(() => {void deskDrive("devices").then(setDevices).catch(() => {});},[]);
  return devices;
}
