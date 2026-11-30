import { useState } from "react";
import { Sidebar, type PageId } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { Toasts } from "./components/Toasts";
import { useAppInit } from "./hooks/useAppInit";
import { DownloadsPage } from "./pages/DownloadsPage";
import { HomePage } from "./pages/HomePage";
import { LibraryPage } from "./pages/LibraryPage";
import { PlannedPage } from "./pages/PlannedPage";
import { SettingsPage } from "./pages/SettingsPage";

export default function App() {
  useAppInit();
  const [page, setPage] = useState<PageId>("home");
  return (
    <div className="flex h-full flex-col">
      <TitleBar />
      <div className="flex min-h-0 flex-1">
        <Sidebar page={page} onNavigate={setPage} />
        <main className="min-w-0 flex-1 overflow-y-auto">
          {page === "home" && <HomePage onNavigate={setPage} />}
          {page === "library" && <LibraryPage />}
          {page === "downloads" && <DownloadsPage onOpenLibrary={() => setPage("library")} />}
          {page === "performance" && (
            <PlannedPage title="Performances" phase={5} description="CPU, RAM, GPU, FPS et décodeur mesurés en temps réel." />
          )}
          {page === "settings" && <SettingsPage />}
        </main>
      </div>
      <Toasts />
    </div>
  );
}
