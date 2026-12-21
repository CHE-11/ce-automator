import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ClipboardEvent, type KeyboardEvent } from "react";
import {
  ArrowLeft,
  ArrowRight,
  ChevronDown,
  Columns2,
  Download,
  EllipsisVertical,
  History,
  House,
  Info,
  Lock,
  Mic,
  Pin,
  RefreshCw,
  RotateCw,
  Search,
  Settings,
  Star,
  TriangleAlert,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import type {
  BookmarkTree,
  BrowserSettings,
  DownloadItem,
  HistoryItem,
  OmniboxState,
  OmniboxSuggestion,
  PermissionGrant,
  TabInfo,
} from "../../../../types/browser";
import {
  activateTab,
  closePopup,
  createTab,
  exitSplit,
  installUpdate,
  goBack,
  goForward,
  listPermissions,
  navigate,
  noteTyped,
  omniboxExtra,
  removeHistory,
  searchHistory,
  onBrowserCommand,
  onDownloadStarted,
  onMicrophoneCapture,
  onOmniboxPick,
  onOmniboxReady,
  onOmniboxRemove,
  onPermissionsChanged,
  onPopupChanged,
  openPopup,
  reload,
  restorePinnedTabs,
  saveSettings,
  setTabsMuted,
  showNotice,
  sendOmniboxState,
  splitWith,
  stop,
  zoomTab,
} from "../../lib/browser-client";
import { accentTint } from "../../lib/accent";
import { cn } from "../../lib/cn";
import { movedToolbarOrder, splitToolbar } from "../../lib/toolbar-pin";
import { httpNeedsConfirm } from "../../lib/http-confirm";
import { buildSuggestions, createCommandSuggestions, inlineCompletion, looksLikeUrl, prepareOmnibox } from "../../lib/omnibox";
import { parsePaletteQuery } from "@/lib/paletteSearch";
import { useOmniboxCommands } from "@/lib/useOmniboxCommands";
import { flattenBookmarks, useUpdateStatus, type WindowTabsState } from "../../lib/use-browser";
import { focusRing } from "../../lib/focus-ring";
import { registerNewTabTyping } from "../../lib/new-tab-typing";
import { useStickyAudio } from "../../lib/use-sticky-audio";
import { IconButton } from "../../components/IconButton";
import { LoadBar } from "../../components/LoadBar";
import { WindowControls } from "../../components/WindowControls";
import { AddressBarExtensions } from "./AddressBarExtensions";
import { ExtensionMenuAction } from "./ExtensionMenuAction";
import { AddressBarFieldExtensions } from "./AddressBarFieldExtensions";
import { ProfileSwitcherButton } from "./ProfileSwitcherButton";
import { activateAddressAction, openAddressOverflow, useAddressOverflow } from "@/lib/useAddressOverflow";

type AddressBarProps = {
  snapshot: WindowTabsState;
  bookmarks: BookmarkTree | null;
  downloads: DownloadItem[];
  history: HistoryItem[];
  settings: BrowserSettings | null;
  /** With vertical tabs there is no tab strip, so the address bar holds the window buttons. */
  windowControls?: boolean;
};

const EMPTY_OMNIBOX: OmniboxState = { suggestions: [], selected: 0 };
/** Page-text search and keyword or answer rows wait until typing pauses. */
const SUGGEST_PAUSE_MS = 150;

/** What the address field shows when the user is not in the middle of typing. */
function committedAddress(url: string | undefined) {
  if (!url || url === "ce://newtab") {
    return "";
  }
  return url;
}

function addressText(tab: TabInfo | undefined) {
  return committedAddress(tab?.url);
}

/**
 * The address already on screen. `navigate` to that URL does not reload: WebView2 ignores a
 * navigation whose target is the current document.
 */
function sameAddress(current: string | undefined, next: string) {
  if (!current) {
    return false;
  }
  const left = current.trim();
  const right = next.trim();
  if (left === right) {
    return true;
  }
  try {
    return new URL(left).href === new URL(right).href;
  } catch {
    return false;
  }
}

function escapeHtml(text: string) {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

/** An HTML link whose label is the page title. A blank title, or a title that is the URL, uses the URL. */
function linkHtml(url: string, title: string) {
  const label = title.trim();
  const text = label && label !== url ? label : url;
  return `<a href="${escapeHtml(url)}">${escapeHtml(text)}</a>`;
}

/**
 * A copy of the whole committed page address. Rich-text paste shows the page title, and plain
 * paste still gets the URL. A partial selection, or text the user typed, stays a plain copy.
 */
function copyCommittedLink(event: ClipboardEvent<HTMLInputElement>, tab: TabInfo | undefined) {
  const input = event.currentTarget;
  const start = input.selectionStart ?? 0;
  const end = input.selectionEnd ?? 0;
  const value = input.value;
  const wholeField = value.length > 0 && start === 0 && end === value.length;
  if (!wholeField || !sameAddress(addressText(tab), value) || !event.clipboardData) {
    return;
  }
  event.preventDefault();
  event.clipboardData.setData("text/plain", value);
  event.clipboardData.setData("text/html", linkHtml(value, tab?.title ?? ""));
}

/**
 * A selection paints its own color, so `text-transparent` does not hide it. After the field blurs,
 * that highlight stays on the full URL while the formatted address (scheme omitted) is drawn too.
 */
function clearAddressSelection(input: HTMLInputElement | null) {
  if (!input) {
    return;
  }
  if (input.selectionStart !== input.selectionEnd) {
    input.setSelectionRange(0, 0);
  }
  input.scrollLeft = 0;
}

function pageOrigin(url: string) {
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return "";
    }
    return parsed.origin;
  } catch {
    return "";
  }
}

export function AddressBar({ snapshot, bookmarks, downloads, history, settings, windowControls = false }: AddressBarProps) {
  const activeTab = snapshot.tabs.find((tab) => tab.id === snapshot.activeId);
  const activeId = activeTab?.id ?? null;
  const activePinned = !!activeTab?.pinned;
  const showSpeakers = useStickyAudio(activeId, !!activeTab?.audible, !!activeTab?.muted);
  const split = snapshot.split ?? null;
  const inSplit = !!split && activeId !== null && (split.left === activeId || split.right === activeId);
  const activeIndex = snapshot.tabs.findIndex((tab) => tab.id === activeId);
  const splitPartner =
    snapshot.tabs.slice(activeIndex + 1).find((tab) => !tab.pinned) ??
    snapshot.tabs
      .slice(0, Math.max(0, activeIndex))
      .reverse()
      .find((tab) => !tab.pinned);
  const canSplit = !!activeTab && !activeTab.pinned && !!splitPartner;
  const restoringPins = useRef(false);
  const restorePins = () => {
    if (restoringPins.current) {
      return;
    }
    restoringPins.current = true;
    void restorePinnedTabs()
      .catch((reason: unknown) => showNotice(String(reason)).catch(() => undefined))
      .finally(() => {
        restoringPins.current = false;
      });
  };

  const toggleSplit = () => {
    if (inSplit) {
      void exitSplit();
    } else if (splitPartner) {
      void splitWith(splitPartner.id);
    }
  };

  const inputRef = useRef<HTMLInputElement>(null);
  const compact = useAddressOverflow();
  const collapsed = compact && "invisible absolute right-0";
  const activeRef = useRef(activeTab);
  const [extensionAction, setExtensionAction] = useState<{ id: string } | null>(null);
  activeRef.current = activeTab;
  const fieldRef = useRef<HTMLDivElement>(null);
  const commands = useOmniboxCommands(snapshot, settings, fieldRef);
  const commandSuggestions = useMemo(() => createCommandSuggestions(commands), [commands]);
  const starRef = useRef<HTMLButtonElement>(null);
  const downloadsRef = useRef<HTMLButtonElement>(null);
  const historyRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLButtonElement>(null);

  const [text, setText] = useState(() => addressText(activeTab));
  const [editing, setEditing] = useState(false);
  const [omnibox, setOmnibox] = useState<OmniboxState>(EMPTY_OMNIBOX);
  const [downloadFlash, setDownloadFlash] = useState(false);
  const [grants, setGrants] = useState<PermissionGrant[]>([]);
  const [micCapture, setMicCapture] = useState<ReadonlySet<number>>(() => new Set());
  const omniboxRef = useRef(omnibox);
  const popupOpenRef = useRef(false);
  /** Bumped when the suggestions are dismissed, so a late search result cannot open them again. */
  const suggestEpoch = useRef(0);
  /** Page-text search and keyword or answer rows, waiting for a pause in typing. */
  const suggestTimer = useRef<number | null>(null);
  /** Identifies the open in flight. Dismissing the list makes that open close itself. */
  const popupTicket = useRef(0);
  const blurTimer = useRef<number | null>(null);
  /** What the user typed. Anything after it in `text` is an inline completion. */
  const typedRef = useRef("");
  const textRef = useRef(text);
  textRef.current = text;
  const editingStateRef = useRef(editing);
  editingStateRef.current = editing;
  /** The new tab was requested, and keystrokes belong to it before that tab is active. */
  const armRef = useRef(false);
  /** Keystrokes that miss the field still count, until the new page view stops taking focus. */
  const redirectKeys = useRef(false);
  const redirectStamp = useRef(0);
  const pendingNav = useRef<string | null>(null);
  /** An http address typed into a new tab that is not active yet. Asked once that tab is loaded. */
  const pendingHttp = useRef<{ url: string; typed: boolean } | null>(null);
  const [httpPrompt, setHttpPrompt] = useState<{ id: number; url: string; typed: boolean } | null>(null);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const restoreRef = useRef<{ text: string; editing: boolean } | null>(null);
  const dismissRef = useRef<() => void>(() => {});
  const completionRange = useRef<[number, number] | null>(null);
  const caretRef = useRef<number | null>(null);
  /** Uncommitted address text for each tab, until a search or Escape. */
  const draftsRef = useRef(new Map<number, string>());
  /** The tab on screen, so a switch can store its text before the next tab replaces it. */
  const shownRef = useRef<{ id: number; url: string } | null>(
    activeTab ? { id: activeTab.id, url: activeTab.url } : null,
  );
  const seenAddress = useRef<{ id: number | null; url: string | undefined }>({
    id: activeId,
    url: activeTab?.url,
  });
  const [selectionTick, setSelectionTick] = useState(0);

  const putDraft = (id: number, url: string, value: string) => {
    if (value === committedAddress(url)) {
      draftsRef.current.delete(id);
    } else {
      draftsRef.current.set(id, value);
    }
  };

  useLayoutEffect(() => {
    const input = inputRef.current;
    if (!input) {
      return;
    }
    const range = completionRange.current;
    if (range) {
      input.setSelectionRange(range[0], range[1], "backward");
      completionRange.current = null;
      return;
    }
    const caret = caretRef.current;
    if (caret !== null) {
      input.setSelectionRange(caret, caret);
      caretRef.current = null;
    }
  }, [text, selectionTick]);

  const bookmarkLinks = useMemo(() => flattenBookmarks(bookmarks), [bookmarks]);
  const omniboxIndex = useMemo(
    () =>
      prepareOmnibox(
        bookmarkLinks,
        history,
        snapshot.windowTabs,
        activeId,
      ),
    [activeId, bookmarkLinks, history, snapshot.windowTabs],
  );
  const bookmarked = !!activeTab && bookmarkLinks.some((link) => link.url === activeTab.url);
  const micOrigin = activeTab ? pageOrigin(activeTab.url) : "";
  const micGrant = grants.find((grant) => grant.origin === micOrigin && grant.kind === "microphone");
  const micPermitted = micGrant?.state === "allow" || micGrant?.state === "session";
  const micLive = activeId !== null && micCapture.has(activeId);
  const showMicrophone = !!activeTab && !!micOrigin && (micPermitted || micLive);

  useEffect(() => {
    const previous = seenAddress.current;
    const nextUrl = activeTab?.url;
    const sameTab = previous.id === activeId;
    const urlChanged = previous.url !== nextUrl;
    seenAddress.current = { id: activeId, url: nextUrl };
    if (sameTab && urlChanged && activeId !== null && !editing) {
      draftsRef.current.delete(activeId);
      typedRef.current = "";
      setText(committedAddress(nextUrl));
      return;
    }
    if (editing) {
      return;
    }
    if (activeId !== null) {
      const draft = draftsRef.current.get(activeId);
      if (draft !== undefined && draft !== committedAddress(nextUrl)) {
        typedRef.current = draft;
        setText(draft);
        return;
      }
    }
    setText(committedAddress(nextUrl));
  }, [activeTab?.url, activeId, editing]);

  useEffect(() => {
    const live = new Set(snapshot.windowTabs.map((tab) => tab.id));
    for (const id of draftsRef.current.keys()) {
      if (!live.has(id)) {
        draftsRef.current.delete(id);
      }
    }
  }, [snapshot.windowTabs]);


  useEffect(() => {
    let closed = false;
    void listPermissions()
      .then((next) => {
        if (!closed) {
          setGrants(next);
        }
      })
      .catch(() => undefined);
    const grantsListen = onPermissionsChanged((next) => setGrants(next));
    const captureListen = onMicrophoneCapture((event) => {
      setMicCapture((current) => {
        const next = new Set(current);
        if (event.active) {
          next.add(event.tabId);
        } else {
          next.delete(event.tabId);
        }
        return next;
      });
    });
    return () => {
      closed = true;
      void grantsListen.then((stop) => stop());
      void captureListen.then((stop) => stop());
    };
  }, []);

  useLayoutEffect(() => {
    const leaving = shownRef.current;
    const arriving = activeRef.current;
    const input = inputRef.current;
    if (blurTimer.current !== null) {
      window.clearTimeout(blurTimer.current);
      blurTimer.current = null;
    }
    if (leaving && leaving.id !== arriving?.id) {
      const gestureOnPrevious = (armRef.current || redirectKeys.current) && leaving.url !== "ce://newtab";
      if (!gestureOnPrevious) {
        putDraft(leaving.id, leaving.url, textRef.current);
      }
    }
    const typingAhead = armRef.current && typedRef.current !== "";
    if (!(typingAhead && arriving?.url === "ce://newtab")) {
      dismissRef.current();
    }
    shownRef.current = arriving ? { id: arriving.id, url: arriving.url } : null;

    if (arriving?.url === "ce://newtab") {
      setEditing(true);
      if (typingAhead) {
        putDraft(arriving.id, arriving.url, textRef.current);
      } else {
        const draft = draftsRef.current.get(arriving.id);
        if (draft) {
          typedRef.current = draft;
          caretRef.current = draft.length;
          setSelectionTick((tick) => tick + 1);
          setText(draft);
          if (input) {
            input.value = draft;
          }
        } else {
          typedRef.current = "";
          setText("");
          if (input) {
            input.value = "";
          }
        }
      }
      input?.focus();
      const queued = pendingNav.current;
      const httpQueued = pendingHttp.current;
      pendingNav.current = null;
      pendingHttp.current = null;
      armRef.current = false;
      restoreRef.current = null;
      if (httpQueued) {
        redirectKeys.current = false;
        typedRef.current = "";
        draftsRef.current.delete(arriving.id);
        setText("");
        setEditing(false);
        input?.blur();
        setHttpPrompt({ id: arriving.id, url: httpQueued.url, typed: httpQueued.typed });
      } else if (queued) {
        redirectKeys.current = false;
        typedRef.current = "";
        draftsRef.current.delete(arriving.id);
        setText(queued);
        setEditing(false);
        input?.blur();
        void navigate(arriving.id, queued);
      }
      return;
    }
    armRef.current = false;
    if (arriving) {
      const draft = draftsRef.current.get(arriving.id);
      const resting = committedAddress(arriving.url);
      if (draft !== undefined && draft !== resting) {
        typedRef.current = draft;
        setText(draft);
      } else {
        typedRef.current = "";
        setText(resting);
      }
    }
    setEditing(false);
  }, [activeId]);

  useLayoutEffect(() => {
    const tab = activeRef.current;
    if (tab && shownRef.current?.id === tab.id) {
      shownRef.current = { id: tab.id, url: tab.url };
    }
  });

  useEffect(() => {
    if (activeRef.current?.url !== "ce://newtab") {
      return;
    }
    const stamp = redirectStamp.current;
    const timer = window.setTimeout(() => {
      if (redirectStamp.current === stamp) {
        redirectKeys.current = false;
      }
    }, 1500);
    return () => window.clearTimeout(timer);
  }, [activeId]);

  const beginNewTab = (force: boolean) => {
    const input = inputRef.current;
    if (!force && (armRef.current || redirectKeys.current)) {
      input?.focus();
      return;
    }
    // The new tab is already showing. Focusing again must not leave the gesture armed,
    // or the next tab switch keeps this field instead of that tab's address.
    if (!force && activeRef.current?.url === "ce://newtab") {
      input?.focus();
      armRef.current = false;
      return;
    }
    const current = activeRef.current;
    if (current) {
      putDraft(current.id, current.url, textRef.current);
    }
    armRef.current = true;
    redirectKeys.current = true;
    redirectStamp.current += 1;
    pendingNav.current = null;
    pendingHttp.current = null;
    setHttpPrompt(null);
    restoreRef.current = { text: textRef.current, editing: editingStateRef.current };
    typedRef.current = "";
    if (blurTimer.current !== null) {
      window.clearTimeout(blurTimer.current);
      blurTimer.current = null;
    }
    if (input) {
      input.value = "";
      input.focus();
      input.setSelectionRange(0, 0);
    }
    setText("");
    setEditing(true);
    dismissRef.current();
  };

  const cancelNewTab = () => {
    if (!armRef.current && !redirectKeys.current && pendingNav.current === null && pendingHttp.current === null) {
      return;
    }
    const queued = pendingNav.current;
    pendingNav.current = null;
    pendingHttp.current = null;
    const restore = restoreRef.current;
    armRef.current = false;
    redirectKeys.current = false;
    restoreRef.current = null;
    if (queued && activeRef.current) {
      void navigate(activeRef.current.id, queued);
      return;
    }
    if (typedRef.current === "" && restore) {
      setText(restore.text);
      setEditing(restore.editing);
      if (!restore.editing) {
        inputRef.current?.blur();
      }
    }
  };

  const beginNewTabRef = useRef(beginNewTab);
  const cancelNewTabRef = useRef(cancelNewTab);
  beginNewTabRef.current = beginNewTab;
  cancelNewTabRef.current = cancelNewTab;

  useEffect(() => {
    return registerNewTabTyping({
      begin: (force) => beginNewTabRef.current(force),
      cancel: () => cancelNewTabRef.current(),
    });
  }, []);

  const wasEditingRef = useRef(false);
  useLayoutEffect(() => {
    const wasEditing = wasEditingRef.current;
    wasEditingRef.current = editing;
    if (wasEditing && !editing) {
      clearAddressSelection(inputRef.current);
    }
  }, [editing]);

  const hideOmnibox = useCallback(() => {
    suggestEpoch.current += 1;
    if (suggestTimer.current !== null) {
      window.clearTimeout(suggestTimer.current);
      suggestTimer.current = null;
    }
    popupTicket.current += 1;
    omniboxRef.current = EMPTY_OMNIBOX;
    setOmnibox(EMPTY_OMNIBOX);
    const wasOpen = popupOpenRef.current;
    popupOpenRef.current = false;
    if (wasOpen) {
      return closePopup();
    }
  }, []);

  const dismissSuggestions = useCallback(() => {
    return hideOmnibox();
  }, [hideOmnibox]);
  dismissRef.current = dismissSuggestions;

  const showOmnibox = useCallback((state: OmniboxState) => {
    omniboxRef.current = state;
    setOmnibox(state);
    const field = fieldRef.current;
    if (!field || state.suggestions.length === 0) {
      return;
    }
    if (popupOpenRef.current) {
      void sendOmniboxState(state);
      return;
    }
    popupOpenRef.current = true;
    const ticket = ++popupTicket.current;
    void openPopup("omnibox", field, {
      placement: "bottom-start",
      focus: false,
      minWidth: field.getBoundingClientRect().width,
    }).finally(() => {
      if (ticket !== popupTicket.current && !popupOpenRef.current) {
        void closePopup();
      }
    });
  }, []);

  const finishEditing = useCallback(() => {
    typedRef.current = "";
    clearAddressSelection(inputRef.current);
    setEditing(false);
    const closing = dismissSuggestions();
    inputRef.current?.blur();
    return closing;
  }, [dismissSuggestions]);

  const openHttpConfirm = useCallback((url: string, destination: { id: number } | { fresh: true }, typed: boolean) => {
    if (blurTimer.current !== null) {
      window.clearTimeout(blurTimer.current);
      blurTimer.current = null;
    }
    typedRef.current = "";
    clearAddressSelection(inputRef.current);
    suggestEpoch.current += 1;
    if (suggestTimer.current !== null) {
      window.clearTimeout(suggestTimer.current);
      suggestTimer.current = null;
    }
    popupTicket.current += 1;
    omniboxRef.current = EMPTY_OMNIBOX;
    setOmnibox(EMPTY_OMNIBOX);
    popupOpenRef.current = false;
    setEditing(false);
    inputRef.current?.blur();
    const params = new URLSearchParams({ url });
    if (typed) {
      params.set("typed", "1");
    }
    if ("fresh" in destination) {
      params.set("new", "1");
    } else {
      params.set("id", String(destination.id));
    }
    const field = fieldRef.current;
    if (!field) {
      return;
    }
    void closePopup().finally(() => {
      void openPopup("http-confirm", field, {
        placement: "bottom-start",
        params: params.toString(),
      });
    });
  }, []);

  const httpAsked = useRef<string | null>(null);
  useEffect(() => {
    if (!httpPrompt) {
      httpAsked.current = null;
      return;
    }
    if (httpPrompt.id !== activeId) {
      httpAsked.current = null;
      setHttpPrompt(null);
      return;
    }
    const tab = snapshot.tabs.find((item) => item.id === httpPrompt.id);
    if (!tab?.loaded) {
      return;
    }
    const key = `${httpPrompt.id}:${httpPrompt.url}`;
    if (httpAsked.current === key) {
      return;
    }
    httpAsked.current = key;
    const prompt = httpPrompt;
    setHttpPrompt(null);
    openHttpConfirm(prompt.url, { id: prompt.id }, prompt.typed);
  }, [activeId, httpPrompt, openHttpConfirm, snapshot.tabs]);

  const pick = useCallback(
    (suggestion: OmniboxSuggestion | null, inNewTab = false) => {
      if (!suggestion && parsePaletteQuery(text).filter) {
        return;
      }
      if (suggestion?.kind === "command") {
        const command = commands.find((item) => item.id === suggestion.commandId);
        if (!command || !omniboxRef.current.suggestions.some((item) => item.commandId === command.id)) {
          return;
        }
        armRef.current = false;
        redirectKeys.current = false;
        pendingNav.current = null;
        pendingHttp.current = null;
        if (activeRef.current) {
          draftsRef.current.delete(activeRef.current.id);
        }
        setText(addressText(activeRef.current));
        void Promise.resolve(finishEditing()).then(() => command.run()).catch(console.error);
        return;
      }
      const target = suggestion ?? { kind: "url" as const, title: text, url: text.trim() };
      if (!target.url) {
        return;
      }
      if (target.kind === "answer") {
        typedRef.current = target.url;
        const tab = activeRef.current;
        if (tab && !((armRef.current || redirectKeys.current) && tab.url !== "ce://newtab")) {
          putDraft(tab.id, tab.url, target.url);
        }
        setText(target.url);
        setEditing(true);
        dismissSuggestions();
        window.setTimeout(() => inputRef.current?.select(), 0);
        return;
      }
      if ((armRef.current || redirectKeys.current) && activeRef.current?.url !== "ce://newtab") {
        if (target.kind === "tab" && target.tabId !== undefined) {
          armRef.current = false;
          redirectKeys.current = false;
          pendingNav.current = null;
          pendingHttp.current = null;
          finishEditing();
          void activateTab(target.tabId);
          return;
        }
        if (httpNeedsConfirm(target.url, settingsRef.current)) {
          pendingNav.current = null;
          pendingHttp.current = {
            url: target.url,
            typed: target.kind === "url" && looksLikeUrl(target.url),
          };
          dismissSuggestions();
          return;
        }
        pendingHttp.current = null;
        pendingNav.current = target.url;
        dismissSuggestions();
        return;
      }
      if (activeRef.current) {
        draftsRef.current.delete(activeRef.current.id);
      }
      const refreshId =
        !inNewTab &&
        target.kind !== "tab" &&
        !(target.kind === "bookmark" && activePinned) &&
        activeRef.current &&
        sameAddress(activeRef.current.url, target.url)
          ? activeRef.current.id
          : null;
      const confirming = refreshId === null && target.kind !== "tab" && httpNeedsConfirm(target.url, settingsRef.current);
      if (target.kind === "url" && looksLikeUrl(target.url) && refreshId === null && !confirming) {
        void noteTyped(target.url);
      }
      if (confirming) {
        const typed = target.kind === "url" && looksLikeUrl(target.url);
        const fresh = inNewTab || activeId === null || (target.kind === "bookmark" && activePinned);
        openHttpConfirm(target.url, fresh || activeId === null ? { fresh: true } : { id: activeId }, typed);
        return;
      }
      finishEditing();
      if (refreshId !== null) {
        void reload(refreshId);
      } else if (target.kind === "tab" && target.tabId !== undefined) {
        void activateTab(target.tabId);
      } else if (inNewTab || activeId === null || (target.kind === "bookmark" && activePinned)) {
        void createTab(target.url);
      } else {
        setText(target.url);
        void navigate(activeId, target.url);
      }
    },
    [activeId, activePinned, commands, dismissSuggestions, finishEditing, openHttpConfirm, text],
  );

  const pickRef = useRef(pick);
  pickRef.current = pick;

  /** Shift+Delete or the row's remove button: drops a history suggestion and its history entry. */
  const removeSuggestion = useCallback(
    (index: number) => {
      const { suggestions, selected } = omniboxRef.current;
      const suggestion = suggestions[index];
      if (!suggestion || suggestion.kind !== "history" || suggestion.historyId === undefined) {
        return false;
      }
      void removeHistory(suggestion.historyId);
      const next = suggestions.filter((_, at) => at !== index);
      if (next.length === 0) {
        hideOmnibox();
      } else {
        showOmnibox({ suggestions: next, selected: Math.min(selected, next.length - 1) });
      }
      return true;
    },
    [hideOmnibox, showOmnibox],
  );
  const removeRef = useRef(removeSuggestion);
  removeRef.current = removeSuggestion;

  useEffect(() => {
    const unlisteners = [
      onOmniboxReady(() => {
        void sendOmniboxState(omniboxRef.current);
      }),
      onOmniboxPick((suggestion) => pickRef.current(suggestion)),
      onOmniboxRemove((index) => {
        removeRef.current(index);
        inputRef.current?.focus();
      }),
      onPopupChanged((change) => {
        if (change.kind !== "omnibox") {
          popupOpenRef.current = false;
        }
      }),
      onBrowserCommand((command) => {
        if (command.startsWith("activate-extension:")) {
          const id = command.slice("activate-extension:".length);
          void closePopup().then(() => setExtensionAction({ id }));
          return;
        }
        if (command.startsWith("address-action:")) {
          activateAddressAction(command.slice("address-action:".length));
          return;
        }
        if (command === "new-tab") {
          beginNewTabRef.current(false);
          return;
        }
        if (command === "focus-address") {
          const input = inputRef.current;
          if (!input) {
            return;
          }
          const resting = addressText(activeRef.current);
          const inProgress =
            input.value !== resting && (document.activeElement === input || redirectKeys.current || armRef.current);
          input.focus();
          if (!inProgress) {
            input.select();
          }
          if (activeRef.current?.url === "ce://newtab") {
            redirectKeys.current = false;
          }
        } else if (command === "bookmark" && starRef.current) {
          openBookmarkEditor(starRef.current);
        } else if (command === "downloads") {
          const anchor = downloadsRef.current ?? menuRef.current;
          if (anchor) {
            void openPopup("downloads", anchor);
          }
        }
      }),
      onDownloadStarted(() => {
        setDownloadFlash(true);
        window.setTimeout(() => setDownloadFlash(false), 1600);
        const anchor = downloadsRef.current;
        if (anchor) {
          // The page keeps the keyboard. A click outside the panel still closes it.
          void openPopup("downloads", anchor, { focus: false });
        }
      }),
    ];
    return () => {
      for (const unlisten of unlisteners) {
        void unlisten.then((stopListening) => stopListening());
      }
    };
  }, []);


  function openBookmarkEditor(anchor: HTMLElement) {
    const tab = activeRef.current;
    if (!tab || tab.url === "ce://newtab") {
      return;
    }
    const params = new URLSearchParams({ url: tab.url, title: tab.title || tab.url });
    void openPopup("bookmark-edit", anchor, { params: params.toString() });
  }

  const onChange = (value: string, inserted: boolean) => {
    typedRef.current = value;
    const input = inputRef.current;
    const atEnd = !input || input.selectionStart === value.length;
    const parsed = parsePaletteQuery(value);
    const completion = !parsed.filter && inserted && atEnd ? inlineCompletion(value, omniboxIndex) : null;
    const shown = completion ?? value;
    const tab = activeRef.current;
    if (tab && !((armRef.current || redirectKeys.current) && tab.url !== "ce://newtab")) {
      putDraft(tab.id, tab.url, shown);
    }
    if (completion) {
      completionRange.current = [value.length, completion.length];
      setSelectionTick((tick) => tick + 1);
    }
    setText(shown);
    setEditing(true);
    const suggestions = buildSuggestions(parsed, omniboxIndex, commandSuggestions, completion);
    if (suggestions.length === 0) {
      hideOmnibox();
    } else {
      showOmnibox({ suggestions, selected: 0 });
    }
    if (suggestTimer.current !== null) {
      window.clearTimeout(suggestTimer.current);
      suggestTimer.current = null;
    }
    const asked = value;
    const query = parsed.text;
    if (!query || (parsed.filter && parsed.filter.group !== "History")) {
      return;
    }
    const epoch = suggestEpoch.current;
    suggestTimer.current = window.setTimeout(() => {
      suggestTimer.current = null;
      if (epoch !== suggestEpoch.current || typedRef.current !== asked) {
        return;
      }
      if (parsed.filter || !looksLikeUrl(query)) {
        void searchHistory(query).then((hits) => {
          if (epoch !== suggestEpoch.current || typedRef.current !== asked || hits.length === 0) {
            return;
          }
          const current = omniboxRef.current.suggestions;
          const seen = new Set(current.map((item) => item.url));
          const extra = hits
            .filter((hit) => !seen.has(hit.url))
            .slice(0, 4)
            .map((hit) => ({ kind: "history" as const, title: hit.title || hit.url, url: hit.url, historyId: hit.id }));
          if (extra.length === 0) {
            return;
          }
          showOmnibox({ suggestions: [...current, ...extra].slice(0, 8), selected: omniboxRef.current.selected });
        });
      }
      if (parsed.filter) {
        return;
      }
      void omniboxExtra(query).then((extra) => {
        if (!extra || epoch !== suggestEpoch.current || typedRef.current !== asked) {
          return;
        }
        const row = {
          kind: extra.answer ? ("answer" as const) : ("url" as const),
          title: extra.title,
          url: extra.url,
        };
        const current = omniboxRef.current.suggestions.filter((item) => item.kind !== "answer" && item.title !== extra.title);
        const withoutSearch = extra.answer ? current : current.filter((item) => item.kind !== "search");
        showOmnibox({ suggestions: [row, ...withoutSearch].slice(0, 8), selected: 0 });
      });
    }, SUGGEST_PAUSE_MS);
  };
  const changeRef = useRef(onChange);
  changeRef.current = onChange;

  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (!redirectKeys.current) {
        return;
      }
      const input = inputRef.current;
      if (!input || document.activeElement === input || event.isComposing) {
        return;
      }
      if (event.ctrlKey || event.metaKey || event.altKey) {
        return;
      }
      const target = event.target;
      if (target instanceof HTMLElement && target.closest("input, textarea, [contenteditable='true']")) {
        return;
      }
      if (event.key === "Enter") {
        event.preventDefault();
        event.stopPropagation();
        input.focus();
        const { suggestions, selected } = omniboxRef.current;
        pickRef.current(suggestions[selected] ?? null, event.altKey);
        return;
      }
      if (event.key === "Backspace") {
        event.preventDefault();
        event.stopPropagation();
        input.focus();
        const start = input.selectionStart ?? input.value.length;
        const end = input.selectionEnd ?? start;
        const next =
          start === end
            ? input.value.slice(0, Math.max(0, start - 1)) + input.value.slice(end)
            : input.value.slice(0, start) + input.value.slice(end);
        changeRef.current(next, false);
        return;
      }
      if (event.key.length !== 1) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      input.focus();
      const start = input.selectionStart ?? input.value.length;
      const end = input.selectionEnd ?? start;
      changeRef.current(input.value.slice(0, start) + event.key + input.value.slice(end), true);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  const moveSelection = (delta: number) => {
    const { suggestions, selected } = omniboxRef.current;
    if (suggestions.length === 0) {
      return;
    }
    const next = (selected + delta + suggestions.length) % suggestions.length;
    const state = { suggestions, selected: next };
    omniboxRef.current = state;
    setOmnibox(state);
    void sendOmniboxState(state);
    const suggestion = suggestions[next];
    if (suggestion.kind !== "search" && !parsePaletteQuery(typedRef.current).filter) {
      const tab = activeRef.current;
      if (tab && !((armRef.current || redirectKeys.current) && tab.url !== "ce://newtab")) {
        putDraft(tab.id, tab.url, suggestion.url);
      }
      setText(suggestion.url);
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Delete" && event.shiftKey && omniboxRef.current.suggestions.length > 0) {
      if (removeSuggestion(omniboxRef.current.selected)) {
        event.preventDefault();
      }
      return;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      moveSelection(1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      moveSelection(-1);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const { suggestions, selected } = omniboxRef.current;
      pick(suggestions[selected] ?? null, event.altKey);
    } else if (event.key === "Escape") {
      event.preventDefault();
      if (omniboxRef.current.suggestions.length > 0) {
        dismissSuggestions();
      } else {
        if (activeId !== null) {
          draftsRef.current.delete(activeId);
        }
        typedRef.current = "";
        setText(addressText(activeTab));
        finishEditing();
      }
    }
  };

  const update = useUpdateStatus();
  const activeDownloads = downloads.filter((item) => item.state === "inProgress");
  const progress = useMemo(() => {
    const sized = activeDownloads.filter((item) => item.totalBytes);
    if (sized.length === 0) {
      return null;
    }
    const total = sized.reduce((sum, item) => sum + (item.totalBytes ?? 0), 0);
    const received = sized.reduce((sum, item) => sum + item.receivedBytes, 0);
    return total > 0 ? Math.min(1, received / total) : null;
  }, [activeDownloads]);

  const { address: addressExtensions, ab: fieldExtensions, tools: secondaryExtensions, all: toolbarOrderIds } = splitToolbar(settings);
  const moveToolbar = (visible: string[], from: string, dropIndex: number) => {
    if (!settings) {
      return;
    }
    const next = movedToolbarOrder(settings, toolbarOrderIds, visible, from, dropIndex);
    if (next) {
      void saveSettings({ ...settings, toolbarOrder: next });
    }
  };
  const addressUncommitted = text !== addressText(activeTab);
  const secure = activeTab?.url.startsWith("https://");
  const insecure = activeTab?.url.startsWith("http://");
  const defaultZoom = !activeTab || activeTab.url.startsWith("ce://") ? 1 : (settings?.pageZoom ?? 100) / 100;
  const zoomPercent = activeTab ? Math.round(activeTab.zoom * 100) : 100;
  const showZoom = !!activeTab && Math.abs(activeTab.zoom - defaultZoom) > 0.001;
  const emphasis = useMemo(() => {
    if (editing || !activeTab || text !== activeTab.url) {
      return null;
    }
    let parsed: URL;
    try {
      parsed = new URL(activeTab.url);
    } catch {
      return null;
    }
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
      return null;
    }
    const host = parsed.hostname;
    const hostAt = activeTab.url.toLowerCase().indexOf(host, activeTab.url.indexOf("//") + 2);
    if (!host || hostAt < 0) {
      return null;
    }
    const site = activeTab.site && host.endsWith(activeTab.site) ? activeTab.site : host;
    const afterHost = activeTab.url.slice(hostAt + host.length);
    return {
      scheme: parsed.protocol === "http:" ? "http://" : "",
      sub: host.slice(0, host.length - site.length),
      site,
      rest: afterHost === "/" ? "" : afterHost,
    };
  }, [activeTab, editing, text]);

  return (
    <div
      id="address-bar"
      className={cn("chrome-toolbar relative flex h-10 shrink-0 items-center gap-1 bg-zinc-900 px-2", windowControls && "pr-0")}
      style={
        settings?.siteAccent && activeTab?.accent
          ? { backgroundColor: accentTint(activeTab.accent, 0.28) }
          : undefined
      }
      data-tauri-drag-region={windowControls ? true : undefined}
    >
      <IconButton
        id="address-back"
        label="Back (Alt+Left)"
        disabled={!activeTab?.canGoBack}
        onClick={() => activeId !== null && void goBack(activeId)}
      >
        <ArrowLeft id="address-back-icon" aria-hidden />
      </IconButton>
      <IconButton
        id="address-forward"
        label="Forward (Alt+Right)"
        disabled={!activeTab?.canGoForward}
        onClick={() => activeId !== null && void goForward(activeId)}
      >
        <ArrowRight id="address-forward-icon" aria-hidden />
      </IconButton>
      {activeTab?.loading ? (
        <IconButton id="address-stop" label="Stop loading" onClick={() => activeId !== null && void stop(activeId)}>
          <X id="address-stop-icon" aria-hidden />
        </IconButton>
      ) : (
        <IconButton
          id="address-reload"
          label="Reload (Ctrl+R)"
          disabled={activeId === null}
          onClick={() => activeId !== null && void reload(activeId)}
        >
          <RotateCw id="address-reload-icon" aria-hidden />
        </IconButton>
      )}
      <IconButton
        id="address-home"
        label="Home"
        disabled={activeId === null}
        onClick={() => {
          if (activeId === null) {
            return;
          }
          const url = settings?.homePage || "ce://bookmarks";
          if (httpNeedsConfirm(url, settings)) {
            openHttpConfirm(url, { id: activeId }, false);
            return;
          }
          void navigate(activeId, url);
        }}
      >
        <House id="address-home-icon" aria-hidden />
      </IconButton>

      <div
        id="address-field"
        ref={fieldRef}
        className={cn(
          "chrome-address-field mx-1 flex h-8 min-w-0 flex-1 items-center gap-2 rounded-full bg-zinc-800 px-3 ring-sky-500/70 transition-shadow",
          editing && "ring-2",
        )}
      >
        {editing || addressUncommitted || !activeTab || activeTab.url === "ce://newtab" ? (
          <Search id="address-field-search" className="size-3.5 shrink-0 text-zinc-400" aria-hidden />
        ) : (
          <button
            id="address-site-info"
            type="button"
            title={secure ? "Connection is secure. View site information" : insecure ? "Not secure. View site information" : "View site information"}
            aria-label="Site information"
            aria-haspopup="dialog"
            className={cn(
              "-ml-1.5 inline-flex h-6 shrink-0 items-center gap-1 rounded-full px-1.5 text-zinc-400 hover:bg-zinc-700 hover:text-zinc-100",
              focusRing,
              insecure && "text-amber-400",
            )}
            onClick={(event) => {
              const anchor = fieldRef.current ?? event.currentTarget;
              void openPopup("site-info", anchor, { params: `id=${activeTab.id}`, placement: "bottom-start" });
            }}
          >
            {secure || activeTab.url.startsWith("ce://") ? (
              <Lock id="address-field-secure" className="size-3.5" aria-hidden />
            ) : insecure ? (
              <>
                <TriangleAlert id="address-field-insecure" className="size-3.5" aria-hidden />
                <span id="address-field-insecure-label" className="text-[11px]">
                  Not secure
                </span>
              </>
            ) : (
              <Info id="address-field-info" className="size-3.5" aria-hidden />
            )}
          </button>
        )}
        <div id="address-input-wrap" className="relative flex min-w-0 flex-1 items-center">
          {emphasis ? (
            <div
              id="address-display"
              aria-hidden
              className="chrome-address-text pointer-events-none absolute inset-0 z-10 flex items-center overflow-hidden whitespace-pre bg-zinc-800 text-sm"
            >
              {emphasis.scheme ? (
                <span id="address-display-scheme" className="text-zinc-500">
                  {emphasis.scheme}
                </span>
              ) : null}
              <span id="address-display-sub" className="text-zinc-400">
                {emphasis.sub}
              </span>
              <span id="address-display-site" className="font-medium text-zinc-100">
                {emphasis.site}
              </span>
              <span id="address-display-rest" className="truncate text-zinc-500">
                {emphasis.rest}
              </span>
            </div>
          ) : null}
          <input
          id="address-input"
          ref={inputRef}
          value={text}
          spellCheck={false}
          autoComplete="off"
          placeholder="Search or enter address"
          aria-label="Address and search bar"
          className={cn(
            "chrome-address-text min-w-0 flex-1 bg-transparent text-sm text-zinc-100 outline-none placeholder:text-zinc-500",
            emphasis &&
              "text-transparent caret-transparent selection:bg-transparent selection:text-transparent [-webkit-text-fill-color:transparent]",
          )}
          onChange={(event) => {
            const inputType = (event.nativeEvent as InputEvent).inputType ?? "";
            onChange(event.target.value, inputType.startsWith("insert"));
          }}
          onCopy={(event) => copyCommittedLink(event, activeRef.current)}
          onKeyDown={onKeyDown}
          onFocus={(event) => {
            if (blurTimer.current !== null) {
              window.clearTimeout(blurTimer.current);
              blurTimer.current = null;
            }
            setEditing(true);
            const input = event.currentTarget;
            if (input.value === addressText(activeRef.current)) {
              input.select();
            }
          }}
          onBlur={() => {
            if (armRef.current || redirectKeys.current) {
              return;
            }
            blurTimer.current = window.setTimeout(() => {
              blurTimer.current = null;
              clearAddressSelection(inputRef.current);
              setEditing(false);
              hideOmnibox();
            }, 250);
          }}
          />
        </div>
        {showZoom ? (
          <button
            id="address-zoom"
            type="button"
            title="Reset to default zoom"
            aria-label={`Page zoom ${zoomPercent} percent. Reset to default`}
            className={cn(
              "shrink-0 rounded bg-zinc-700 px-1.5 text-[11px] text-zinc-300 hover:bg-zinc-600 hover:text-zinc-100",
              focusRing,
            )}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => activeId !== null && void zoomTab(activeId, "reset")}
          >
            {zoomPercent}%
          </button>
        ) : null}
        {activeTab && showSpeakers ? (
          <button
            id="address-speakers"
            type="button"
            title={activeTab.muted ? "Unmute this tab" : "Mute this tab"}
            aria-label={activeTab.muted ? "Unmute this tab" : "Mute this tab"}
            className={cn(
              "inline-flex size-6 shrink-0 items-center justify-center rounded-full hover:bg-zinc-700",
              focusRing,
              activeTab.muted ? "text-zinc-400 hover:text-zinc-100" : "text-sky-400",
            )}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => activeId !== null && void setTabsMuted([activeId], !activeTab.muted)}
          >
            {activeTab.muted ? (
              <VolumeX id="address-speakers-icon" className="size-3.5" aria-hidden />
            ) : (
              <Volume2 id="address-speakers-icon" className="size-3.5" aria-hidden />
            )}
          </button>
        ) : null}
        {showMicrophone ? (
          <button
            id="address-microphone"
            type="button"
            title={micLive ? "This site is using your microphone" : "Microphone is allowed on this site"}
            aria-label={micLive ? "This site is using your microphone" : "Microphone is allowed on this site"}
            aria-haspopup="dialog"
            className={cn(
              "inline-flex size-6 shrink-0 items-center justify-center rounded-full hover:bg-zinc-700",
              focusRing,
              micLive ? "text-sky-400" : "text-zinc-400 hover:text-zinc-100",
            )}
            onMouseDown={(event) => event.preventDefault()}
            onClick={(event) => {
              if (!activeTab) {
                return;
              }
              const anchor = fieldRef.current ?? event.currentTarget;
              void openPopup("site-info", anchor, { params: `id=${activeTab.id}&view=microphone`, placement: "bottom-start" });
            }}
          >
            <Mic id="address-microphone-icon" className="size-3.5" aria-hidden />
          </button>
        ) : null}
        <div
          id="address-field-actions"
          data-overflow-anchor={compact ? "address-overflow" : undefined}
          className={cn("flex w-max shrink-0 items-center gap-2 empty:hidden", collapsed)}
        >
          <AddressBarFieldExtensions
            fieldExtensions={fieldExtensions}
            activeTab={activeTab}
            settings={settings}
            onMove={(from, dropIndex) => moveToolbar(fieldExtensions, from, dropIndex)}
          />
        </div>
        <button
          id="address-star"
          ref={starRef}
          type="button"
          title={bookmarked ? "Edit bookmark (Ctrl+D)" : "Bookmark this tab (Ctrl+D)"}
          aria-label="Bookmark this tab"
          disabled={!activeTab || activeTab.url === "ce://newtab"}
          className="inline-flex size-6 shrink-0 items-center justify-center rounded-full text-zinc-400 hover:bg-zinc-700 hover:text-zinc-100 disabled:opacity-30"
          onClick={(event) => openBookmarkEditor(event.currentTarget)}
        >
          <Star
            id="address-star-icon"
            className={cn("size-3.5", bookmarked && "fill-sky-400 text-sky-400")}
            aria-hidden
          />
        </button>
      </div>

      {compact ? (
        <IconButton
          id="address-overflow"
          label="Extensions and tools"
          aria-haspopup="menu"
          className={cn(downloadFlash && "animate-pulse bg-sky-500/25 text-sky-300")}
          onClick={(event) => void openAddressOverflow(event.currentTarget)}
        >
          <ChevronDown id="address-overflow-icon" aria-hidden />
        </IconButton>
      ) : null}
      {extensionAction && (
        <ExtensionMenuAction
          action={extensionAction}
          settings={settings}
          activeTab={activeTab}
          pinned={addressExtensions.includes(extensionAction.id) || fieldExtensions.includes(extensionAction.id) ||
            (settings?.showToolsToolbar !== false && secondaryExtensions.includes(extensionAction.id))}
        />
      )}
      <div
        id="address-actions"
        data-overflow-anchor={compact ? "address-overflow" : undefined}
        className={cn("flex w-max shrink-0 items-center gap-1", collapsed)}
      >
        <AddressBarExtensions
          addressExtensions={addressExtensions}
          hasSecondaryExtensions={secondaryExtensions.length > 0}
          activeTab={activeTab}
          settings={settings}
          onMove={(from, dropIndex) => moveToolbar(addressExtensions, from, dropIndex)}
        />

        <div id="address-extensions-end" className="mx-0.5 h-4 w-px shrink-0 bg-zinc-600" />

        <IconButton
          id="address-downloads"
          ref={downloadsRef}
          label="Downloads (Ctrl+J)"
          className={cn(downloadFlash && "animate-pulse bg-sky-500/25 text-sky-300")}
          onClick={(event) =>
            void openPopup("downloads", event.currentTarget)
          }
        >
          {activeDownloads.length > 0 ? (
            <svg id="address-downloads-ring" className="-rotate-90" viewBox="0 0 36 36" aria-hidden>
              <circle id="address-downloads-ring-track" cx="18" cy="18" r="16" fill="none" stroke="rgb(63 63 70)" strokeWidth="3" />
              <circle
                id="address-downloads-ring-value"
                cx="18"
                cy="18"
                r="16"
                fill="none"
                stroke="rgb(56 189 248)"
                strokeWidth="3"
                strokeLinecap="round"
                style={{ strokeDasharray: `${(progress ?? 0.25) * 100.5} 100.5` }}
                className={progress === null ? "origin-center animate-spin" : "transition-[stroke-dasharray] duration-300"}
              />
            </svg>
          ) : (
            <Download id="address-downloads-icon" aria-hidden />
          )}
        </IconButton>

        <IconButton
          id="address-history"
          ref={historyRef}
          label="History"
          onClick={(event) => void openPopup("history", event.currentTarget)}
        >
          <History id="address-history-icon" aria-hidden />
        </IconButton>
        <IconButton
          id="address-split"
          label={inSplit ? "Exit split view" : "Split view with the next tab"}
          active={inSplit}
          disabled={!inSplit && !canSplit}
          onClick={toggleSplit}
        >
          <Columns2 id="address-split-icon" aria-hidden />
        </IconButton>
        <div
          id="address-pin-menu-anchor"
          className="shrink-0"
          onContextMenu={(event) => {
            event.preventDefault();
            const params = new URLSearchParams();
            if (activeTab?.url) {
              params.set("url", activeTab.url);
            }
            void openPopup("pin-menu", { x: event.clientX, y: event.clientY }, { params: params.toString() });
          }}
        >
          <IconButton id="address-restore-pins" label="Refresh pinned tabs" onClick={restorePins}>
            <Pin id="address-restore-pins-icon" aria-hidden />
          </IconButton>
        </div>

        <ProfileSwitcherButton />
        <IconButton id="address-settings" label="Settings" onClick={() => void createTab("ce://settings")}>
          <Settings id="address-settings-icon" aria-hidden />
        </IconButton>
        {update?.available ? (
          <button
            id="address-update"
            type="button"
            title={update.installing ? "Downloading the update…" : `Restart to update to ${update.available}`}
            aria-label={update.installing ? "Downloading the update…" : "Click to Update!"}
            disabled={update.installing}
            className={cn(
              "relative inline-flex h-6 shrink-0 items-center gap-1.5 rounded-full bg-sky-500 px-2.5 text-xs font-medium text-white ring-2 ring-sky-300 shadow-[0_0_12px_var(--app-sky-400)] hover:bg-sky-400 disabled:pointer-events-none disabled:bg-sky-600 disabled:opacity-100",
              focusRing,
            )}
            onClick={() => void installUpdate()}
          >
            <RefreshCw
              id="address-update-icon"
              aria-hidden
              strokeWidth={2.75}
              className={cn("size-4", update.installing && "animate-spin")}
            />
            <span id="address-update-label">{update.installing ? "Updating…" : "Click to Update!"}</span>
          </button>
        ) : null}

      </div>
      <IconButton
        id="address-menu"
        ref={menuRef}
        label="Menu"
        onClick={(event) => void openPopup("address-bar-ellipsis-menu", event.currentTarget)}
      >
        <EllipsisVertical id="address-menu-icon" aria-hidden />
      </IconButton>
      <span id="address-omnibox-count" className="sr-only">
        {omnibox.suggestions.length} suggestions
      </span>
      {windowControls ? (
        <>
          <div id="address-drag-space" className="h-full w-6 shrink-0" data-tauri-drag-region />
          <WindowControls />
        </>
      ) : null}
      <LoadBar id="address-load-bar" progress={activeTab?.progress ?? 0} loading={activeTab?.loading ?? false} />
    </div>
  );
}
