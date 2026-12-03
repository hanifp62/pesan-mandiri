import { initializeApp, getApps, type FirebaseApp } from 'firebase/app';

// Firebase Web App configuration for project websitepos-id (Firebase Hosting & SDK)
const firebaseConfig = {
  apiKey: import.meta.env.VITE_FIREBASE_API_KEY || 'AIzaSyDb5w6GdIOzfRpFIR87HcKXWAc2Xg84hTM',
  authDomain: import.meta.env.VITE_FIREBASE_AUTH_DOMAIN || 'websitepos-id.firebaseapp.com',
  projectId: import.meta.env.VITE_FIREBASE_PROJECT_ID || 'websitepos-id',
  storageBucket:
    import.meta.env.VITE_FIREBASE_STORAGE_BUCKET || 'websitepos-id.firebasestorage.app',
  messagingSenderId: import.meta.env.VITE_FIREBASE_MESSAGING_SENDER_ID || '179786724568',
  appId: import.meta.env.VITE_FIREBASE_APP_ID || '1:179786724568:web:9d0f569a7487de049453ad',
};

export const firebaseApp: FirebaseApp =
  getApps().length > 0 ? getApps()[0] : initializeApp(firebaseConfig);
