import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";

import { Community } from "../api/community";
import { array, object, str } from "../api/decode";
import type { Hub } from "../api/hub";
import {
  NO_SWITCHES,
  type Brand,
  type Switches,
  type User,
} from "../api/types";
import { applyBrand } from "../brand/brand";

export interface AppState {
  hub: Hub;
  brand: Brand;
  /** Null when signed out. */
  user: User | null;
  /** Still finding out whether this browser has a session. */
  restoring: boolean;
  /** The journal, live calls, events and traders calls. */
  community: Community;
  /**
   * The brand's switches for the member's sections, from `GET /v1/me`. Null
   * while they load. A hub that does not answer reads as all off: the
   * sections then say they are coming, never show an error.
   */
  switches: Switches | null;
  /** Staff marked this member a trader: they have a profile to edit. */
  provider: boolean;
  capabilities: string[];
}

const AppContext = createContext<AppState | null>(null);

export function useApp(): AppState {
  const state = useContext(AppContext);
  if (!state) throw new Error("useApp outside AppProvider");
  return state;
}

/** A section's switch: true only once the hub has said it is on. */
export function useSwitch(name: keyof Switches): boolean {
  return useApp().switches?.[name] === true;
}

export function AppProvider({
  hub,
  brand,
  children,
}: {
  hub: Hub;
  brand: Brand;
  children: ReactNode;
}) {
  const [user, setUser] = useState<User | null>(hub.session.currentUser);
  const [activeBrand, setActiveBrand] = useState<Brand>(brand);
  const [restoring, setRestoring] = useState(
    hub.session.remembered && hub.session.currentUser === null,
  );
  const [me, setMe] = useState<{
    switches: Switches;
    provider: boolean;
  } | null>(null);
  const [capabilities, setCapabilities] = useState<string[]>([]);
  const community = useMemo(() => new Community(hub), [hub]);

  useEffect(() => hub.session.subscribe(setUser), [hub]);

  useEffect(() => {
    if (!restoring) return;
    let live = true;
    // The session's refresh is single-flight, so a second run of this effect
    // (React's development double run) shares the first request.
    hub.session
      .accessToken()
      // A refused session is already forgotten; a network failure keeps it
      // stored for the next visit, and the member sees the sign-in page.
      .catch(() => undefined)
      .finally(() => {
        if (live) setRestoring(false);
      });
    return () => {
      live = false;
    };
  }, [hub, restoring]);

  // Cross-subdomain single-sign-on: when visiting a sibling subdomain of the
  // same white-label brand (root, live.*, monitoring.*) with no local token
  // yet, silently exchange the brand's HttpOnly SSO cookie once.
  useEffect(() => {
    if (restoring || user !== null || hub.session.remembered) return;
    let live = true;
    void hub.exchangeSso().then(() => {
      if (!live) return;
    });
    return () => {
      live = false;
    };
  }, [hub, restoring, user]);

  // The brand's switches, read again for each member who signs in.
  const userId = user?.id ?? null;
  useEffect(() => {
    setMe(null);
    setCapabilities([]);
    if (userId === null || restoring) return;
    let live = true;
    hub
      .call("/v1/me/capabilities", object({ capabilities: array(str) }))
      .then((m) => {
        if (live) setCapabilities(m.capabilities);
      })
      .catch(() => {
        if (live) setCapabilities([]);
      });
    hub
      .me()
      .then((m) => {
        if (live)
          setMe({ switches: m.tenant.switches, provider: m.user.provider });
      })
      .catch(() => {
        if (live) setMe({ switches: NO_SWITCHES, provider: false });
      });
    return () => {
      live = false;
    };
  }, [hub, userId, restoring]);

  useEffect(() => {
    const onStorage = (e: StorageEvent) => {
      if (e.key === null || e.key.startsWith("gd.session."))
        hub.session.signedOutElsewhere();
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, [hub]);

  // On the shared platform domain, adopt the signed-in member's own brand
  // (name, accent, logo) and revert to the site's default brand on sign-out.
  const userTenant = user?.tenant_id ?? null;
  useEffect(() => {
    if (!userTenant || userTenant === brand.id) {
      setActiveBrand(brand);
      applyBrand(brand);
      return;
    }
    let live = true;
    hub
      .brandInfo(userTenant)
      .then((loaded) => {
        if (!live) return;
        setActiveBrand(loaded);
        applyBrand(loaded);
      })
      .catch(() => {
        if (!live) return;
        setActiveBrand(brand);
        applyBrand(brand);
      });
    return () => {
      live = false;
    };
  }, [hub, brand, userTenant]);

  const value: AppState = {
    hub,
    brand: activeBrand,
    user,
    restoring,
    community,
    switches: user ? (me?.switches ?? null) : NO_SWITCHES,
    provider: me?.provider ?? user?.provider ?? false,
    capabilities: user ? capabilities : [],
  };
  return <AppContext.Provider value={value}>{children}</AppContext.Provider>;
}
