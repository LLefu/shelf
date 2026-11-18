import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, errorMessage } from "../api";
import type { Game, SgdbGame, SgdbGrid } from "../types";
import { Icon } from "./Icon";

interface Props {
  game: Game;
  onClose: () => void;
  onChanged: () => void;
  onOpenSettings: () => void;
}

/** Pick a cover from SteamGridDB (or a local file) for one game. */
export function CoverPicker({ game, onClose, onChanged, onOpenSettings }: Props) {
  const [hasKey, setHasKey] = useState<boolean | null>(null);
  const [match, setMatch] = useState<SgdbGame | null>(null);
  const [query, setQuery] = useState(game.title);
  const [results, setResults] = useState<SgdbGame[] | null>(null);
  const [grids, setGrids] = useState<SgdbGrid[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [applying, setApplying] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const loadGrids = async (g: SgdbGame) => {
    setMatch(g);
    setResults(null);
    setGrids(null);
    setLoading(true);
    setError(null);
    try {
      setGrids(await api.sgdbGrids(g.id));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setLoading(false);
    }
  };

  const search = async () => {
    setLoading(true);
    setError(null);
    try {
      setResults(await api.sgdbSearch(query));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setLoading(false);
    }
  };

  // Start with the matching SteamGridDB game; fall back to a search on the title.
  useEffect(() => {
    (async () => {
      const key = await api.getSgdbSettings().catch(() => false);
      setHasKey(key);
      if (!key) return;
      setLoading(true);
      try {
        const g = await api.sgdbFindGame(game.id);
        if (g) await loadGrids(g);
        else setResults(await api.sgdbSearch(game.title));
      } catch (e) {
        setError(errorMessage(e));
      } finally {
        setLoading(false);
      }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [game.id]);

  const apply = async (grid: SgdbGrid) => {
    setApplying(grid.id);
    setError(null);
    try {
      await api.setCoverFromUrl(game.id, grid.url);
      onChanged();
      onClose();
    } catch (e) {
      setError(errorMessage(e));
      setApplying(null);
    }
  };

  const pickFile = async () => {
    const file = await open({
      title: "Choose a cover image (portrait, 2:3 works best)",
      filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp", "gif", "avif"] }],
    });
    if (typeof file !== "string") return;
    try {
      await api.setCover(game.id, file);
      onChanged();
      onClose();
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const resetCover = async () => {
    try {
      await api.setCover(game.id, null);
      onChanged();
      onClose();
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  return (
    <div className="backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="dialog wide">
        <header>
          <h2>Cover for {game.title}</h2>
          <button type="button" className="icon-btn" onClick={onClose} title="Close">
            <Icon name="close" />
          </button>
        </header>

        <div className="picker-body">
          {hasKey === false ? (
            <div className="empty small-empty">
              <p className="muted">
                Add a free SteamGridDB API key in Settings to browse thousands of community covers.
              </p>
              <button className="btn primary" onClick={onOpenSettings}>
                Open Settings
              </button>
            </div>
          ) : (
            <>
              <form
                className="picker-search"
                onSubmit={(e) => {
                  e.preventDefault();
                  search();
                }}
              >
                <div className="search grow">
                  <Icon name="search" />
                  <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search SteamGridDB" />
                </div>
                <button className="btn" type="submit" disabled={!query.trim() || loading}>
                  Search
                </button>
              </form>

              {match && !results && (
                <p className="muted picker-match">
                  Showing covers for <b>{match.name}</b>
                  {match.releaseDate ? ` (${new Date(match.releaseDate * 1000).getFullYear()})` : ""}. Wrong game?
                  Search above.
                </p>
              )}
              {error && <p className="error">{error}</p>}

              {results ? (
                results.length === 0 ? (
                  <p className="muted picker-match">No games found on SteamGridDB for "{query}".</p>
                ) : (
                  <div className="picker-results">
                    {results.map((r) => (
                      <button key={r.id} className="picker-result" onClick={() => loadGrids(r)}>
                        <span>{r.name}</span>
                        {r.releaseDate && <span className="muted">{new Date(r.releaseDate * 1000).getFullYear()}</span>}
                      </button>
                    ))}
                  </div>
                )
              ) : loading ? (
                <div className="picker-loading">
                  <span className="spinner" /> Loading covers…
                </div>
              ) : grids && grids.length === 0 ? (
                <p className="muted picker-match">SteamGridDB has no portrait covers for this game yet.</p>
              ) : (
                grids && (
                  <div className="picker-grid">
                    {grids.map((g) => (
                      <button
                        key={g.id}
                        className={`picker-thumb${applying === g.id ? " applying" : ""}`}
                        onClick={() => apply(g)}
                        disabled={applying !== null}
                      >
                        <img src={g.thumb} alt="" loading="lazy" draggable={false} />
                        {applying === g.id && (
                          <span className="picker-applying">
                            <span className="spinner" />
                          </span>
                        )}
                      </button>
                    ))}
                  </div>
                )
              )}
            </>
          )}
        </div>

        <footer>
          {game.hasCustomCover && (
            <button type="button" className="btn ghost" onClick={resetCover}>
              Use default cover
            </button>
          )}
          <div className="spacer" />
          <button type="button" className="btn" onClick={pickFile}>
            Choose file…
          </button>
        </footer>
      </div>
    </div>
  );
}
