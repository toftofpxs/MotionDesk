import { useState } from "react";
import { Sidebar, type PageId } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { Toasts } from "./components/Toasts";
import { UpdateDialog } from "./components/UpdateDialog";
import { useAppInit } from "./hooks/useAppInit";
import { DownloadsPage } from "./pages/DownloadsPage";
import { HomePage } from "./pages/HomePage";
import { LibraryPage } from "./pages/LibraryPage";
import { PersonalizePage } from "./pages/PersonalizePage";
import { PerformancePage } from "./pages/PerformancePage";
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
          {page === "personalize" && <PersonalizePage />}
          {page === "downloads" && <DownloadsPage onOpenLibrary={() => setPage("library")} />}
          {page === "performance" && <PerformancePage />}
          {page === "settings" && <SettingsPage />}
        </main>
      </div>
      <UpdateDialog />
      <Toasts />
    </div>
  );
}
