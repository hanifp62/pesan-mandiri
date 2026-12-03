import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from 'react';
import { api, getPinSessionToken, setPinSessionToken } from '../lib/api';
import { supabase } from '../lib/supabase';
import type { Outlet, StaffProfile } from '../types/pos';

interface AuthState {
  loading: boolean;
  staff: StaffProfile | null;
  outlet: Outlet | null;
  authMode: 'pin' | 'supabase_jwt' | null;
  refreshMe: () => Promise<void>;
  loginWithPin: (staffCode: string, pin: string, outletSlug?: string) => Promise<StaffProfile>;
  loginAdminEmail: (email: string, password: string) => Promise<StaffProfile>;
  signUpAdminEmail: (email: string, password: string) => Promise<{ needsEmailConfirm: boolean }>;
  logout: () => Promise<void>;
}

const AuthContext = createContext<AuthState | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [loading, setLoading] = useState(true);
  const [staff, setStaff] = useState<StaffProfile | null>(null);
  const [outlet, setOutlet] = useState<Outlet | null>(null);
  const [authMode, setAuthMode] = useState<'pin' | 'supabase_jwt' | null>(null);

  const refreshMe = useCallback(async () => {
    const hasPin = Boolean(getPinSessionToken());
    const { data: supaData } = await supabase.auth.getSession();
    const hasSupa = Boolean(supaData.session?.access_token);

    if (!hasPin && !hasSupa) {
      setStaff(null);
      setOutlet(null);
      setAuthMode(null);
      setLoading(false);
      return;
    }

    try {
      const me = await api.getMe();
      setStaff(me.staff);
      setOutlet(me.outlet);
      setAuthMode(me.auth_mode);
    } catch {
      if (hasPin) setPinSessionToken(null);
      setStaff(null);
      setOutlet(null);
      setAuthMode(null);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refreshMe();
    const {
      data: { subscription },
    } = supabase.auth.onAuthStateChange((_event, session) => {
      if (!getPinSessionToken()) {
        if (session) {
          void refreshMe();
        } else {
          setStaff(null);
          setOutlet(null);
          setAuthMode(null);
        }
      }
    });
    return () => subscription.unsubscribe();
  }, [refreshMe]);

  const loginWithPin = useCallback(
    async (staffCode: string, pin: string, outletSlug = 'demo') => {
      const res = await api.pinLogin({ staff_code: staffCode, pin, outlet_slug: outletSlug });
      setPinSessionToken(res.session_token);
      setStaff(res.staff);
      setOutlet(res.outlet);
      setAuthMode('pin');
      return res.staff;
    },
    []
  );

  const loginAdminEmail = useCallback(async (email: string, password: string) => {
    setPinSessionToken(null);
    const { error } = await supabase.auth.signInWithPassword({ email, password });
    if (error) {
      throw new Error(
        error.message === 'Invalid login credentials'
          ? 'Email atau kata sandi salah. Silakan periksa kembali.'
          : error.message
      );
    }
    const me = await api.getMe();
    setStaff(me.staff);
    setOutlet(me.outlet);
    setAuthMode(me.auth_mode);
    return me.staff;
  }, []);

  const signUpAdminEmail = useCallback(async (email: string, password: string) => {
    setPinSessionToken(null);
    const { data, error } = await supabase.auth.signUp({ email, password });
    if (error) {
      throw new Error(error.message);
    }
    if (!data.session) {
      return { needsEmailConfirm: true };
    }
    const me = await api.getMe();
    setStaff(me.staff);
    setOutlet(me.outlet);
    setAuthMode(me.auth_mode);
    return { needsEmailConfirm: false };
  }, []);

  const logout = useCallback(async () => {
    try {
      if (getPinSessionToken()) {
        await api.logoutPin();
      }
    } catch {
      // best effort revoke
    }
    setPinSessionToken(null);
    await supabase.auth.signOut();
    setStaff(null);
    setOutlet(null);
    setAuthMode(null);
  }, []);

  const value = useMemo<AuthState>(
    () => ({
      loading,
      staff,
      outlet,
      authMode,
      refreshMe,
      loginWithPin,
      loginAdminEmail,
      signUpAdminEmail,
      logout,
    }),
    [loading, staff, outlet, authMode, refreshMe, loginWithPin, loginAdminEmail, signUpAdminEmail, logout]
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthState {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error('useAuth harus dipakai di dalam AuthProvider');
  return ctx;
}
