using ClipStack.Core.Models;
using Microsoft.Data.Sqlite;

namespace ClipStack.Core.Storage;

/// <summary>
/// SQLite-backed item store. A single connection guarded by a lock; SQLite is
/// used in WAL mode so reads never block the clipboard ingest path.
/// </summary>
public sealed class ItemStore : IDisposable
{
    private const string SelectColumns =
        "id, content_hash, type, text, html, rtf, image_path, source_app, source_title, " +
        "created_at, last_used_at, use_count, pinned, pinned_at, is_link";

    /// <summary>
    /// List rows need enough text for the two-line preview and the 4000-char hover tip, not the
    /// whole entry: a copied log or base64 blob can be megabytes and holding 200 of them for a
    /// panel that is about to be hidden again is wasted memory. HTML and RTF are dropped too;
    /// <see cref="GetById"/> loads the full row when the user actually pastes or edits.
    /// </summary>
    private const string SelectSummaryColumns =
        "id, content_hash, type, " +
        "CASE WHEN type = 'file' THEN text ELSE substr(text, 1, 4096) END AS text, " +
        "NULL AS html, NULL AS rtf, image_path, source_app, source_title, " +
        "created_at, last_used_at, use_count, pinned, pinned_at, is_link";

    private const string Schema = """
        CREATE TABLE IF NOT EXISTS items (
            id           INTEGER PRIMARY KEY,
            content_hash TEXT    NOT NULL,
            type         TEXT    NOT NULL CHECK (type IN ('text', 'image', 'file')),
            text         TEXT,
            html         TEXT,
            rtf          TEXT,
            image_path   TEXT,
            source_app   TEXT,
            source_title TEXT,
            created_at   INTEGER NOT NULL,
            last_used_at INTEGER NOT NULL,
            use_count    INTEGER NOT NULL DEFAULT 0,
            pinned       INTEGER NOT NULL DEFAULT 0,
            pinned_at    INTEGER,
            is_link      INTEGER NOT NULL DEFAULT 0
        );

        CREATE UNIQUE INDEX IF NOT EXISTS ux_items_hash   ON items(content_hash);
        CREATE INDEX        IF NOT EXISTS ix_items_recent ON items(last_used_at DESC);
        CREATE INDEX        IF NOT EXISTS ix_items_pinned ON items(pinned, pinned_at DESC);

        PRAGMA user_version = 2;
        """;

    private readonly SqliteConnection _connection;
    private readonly string _imagesDirectory;
    private readonly object _gate = new();
    private bool _disposed;

    public ItemStore(string databasePath, string? imagesDirectory = null)
    {
        var directory = Path.GetDirectoryName(Path.GetFullPath(databasePath));
        if (!string.IsNullOrEmpty(directory))
        {
            Directory.CreateDirectory(directory);
        }

        _imagesDirectory = imagesDirectory ?? Path.Combine(directory ?? AppPaths.Root, "images");
        Directory.CreateDirectory(_imagesDirectory);

        var connectionString = new SqliteConnectionStringBuilder
        {
            DataSource = databasePath,
            Mode = SqliteOpenMode.ReadWriteCreate,
            Cache = SqliteCacheMode.Private,
            Pooling = false,
        }.ToString();

        _connection = new SqliteConnection(connectionString);
        _connection.Open();

        Execute("PRAGMA journal_mode = WAL;");
        Execute("PRAGMA synchronous = NORMAL;");
        Execute(Schema);
        EnsureLinkColumn();
        Execute("CREATE INDEX IF NOT EXISTS ix_items_link ON items(is_link, last_used_at DESC);");
    }

    /// <summary>
    /// Adds the is_link column to databases created before it existed (user_version 1) and
    /// classifies their text rows, so the 链接 filter works on an existing history.
    /// </summary>
    private void EnsureLinkColumn()
    {
        using (var check = _connection.CreateCommand())
        {
            check.CommandText = "PRAGMA table_info(items);";
            using var reader = check.ExecuteReader();
            var present = false;
            while (reader.Read())
            {
                if (string.Equals(reader.GetString(1), "is_link", StringComparison.OrdinalIgnoreCase))
                {
                    present = true;
                    break;
                }
            }

            if (present)
            {
                return;
            }
        }

        Execute("ALTER TABLE items ADD COLUMN is_link INTEGER NOT NULL DEFAULT 0;");

        var textItems = new List<(long Id, string? Text)>();
        using (var select = _connection.CreateCommand())
        {
            select.CommandText = "SELECT id, text FROM items WHERE type = 'text';";
            using var reader = select.ExecuteReader();
            while (reader.Read())
            {
                textItems.Add((reader.GetInt64(0), reader.IsDBNull(1) ? null : reader.GetString(1)));
            }
        }

        using var update = _connection.CreateCommand();
        update.CommandText = "UPDATE items SET is_link = 1 WHERE id = $id;";
        var idParameter = update.Parameters.Add("$id", SqliteType.Integer);

        foreach (var (id, text) in textItems)
        {
            if (!LinkText.Is(text))
            {
                continue;
            }

            idParameter.Value = id;
            update.ExecuteNonQuery();
        }
    }

    /// <summary>
    /// Inserts a new item, or refreshes an existing one with the same content hash
    /// (bumping last_used_at / use_count instead of creating a duplicate).
    /// </summary>
    public ClipItem AddOrTouch(ClipPayload payload, long nowMs)
    {
        lock (_gate)
        {
            var imagePath = payload.ImagePng is { Length: > 0 } image
                ? SaveImageLocked(payload.ContentHash, image)
                : null;

            using (var command = _connection.CreateCommand())
            {
                // RETURNING saves the follow-up SELECT by hash; the upsert already knows the row.
                command.CommandText = $"""
                    INSERT INTO items
                        (content_hash, type, text, html, rtf, image_path, source_app, source_title,
                         created_at, last_used_at, use_count, pinned, is_link)
                    VALUES
                        ($hash, $type, $text, $html, $rtf, $image, $app, $title, $now, $now, 0, 0, $link)
                    ON CONFLICT(content_hash) DO UPDATE SET
                        last_used_at = $now,
                        use_count    = use_count + 1,
                        image_path   = COALESCE(image_path, $image),
                        is_link      = $link
                    RETURNING {SelectColumns};
                    """;
                command.Parameters.AddWithValue("$hash", payload.ContentHash);
                command.Parameters.AddWithValue("$type", payload.Type.ToDbValue());
                command.Parameters.AddWithValue("$text", (object?)payload.Text ?? DBNull.Value);
                command.Parameters.AddWithValue("$html", (object?)payload.Html ?? DBNull.Value);
                command.Parameters.AddWithValue("$rtf", (object?)payload.Rtf ?? DBNull.Value);
                command.Parameters.AddWithValue("$image", (object?)imagePath ?? DBNull.Value);
                command.Parameters.AddWithValue("$app", (object?)payload.SourceApp ?? DBNull.Value);
                command.Parameters.AddWithValue("$title", (object?)payload.SourceTitle ?? DBNull.Value);
                command.Parameters.AddWithValue("$now", nowMs);
                command.Parameters.AddWithValue(
                    "$link",
                    payload.Type == ClipType.Text && LinkText.Is(payload.Text) ? 1 : 0);

                using var reader = command.ExecuteReader();
                return reader.Read()
                    ? Map(reader)
                    : throw new InvalidOperationException("Item disappeared right after insert.");
            }
        }
    }

    /// <summary>Marks an item as used (paste, copy back) without changing its content.</summary>
    public void Touch(long id, long nowMs)
    {
        lock (_gate)
        {
            using var command = _connection.CreateCommand();
            command.CommandText = "UPDATE items SET last_used_at = $now, use_count = use_count + 1 WHERE id = $id;";
            command.Parameters.AddWithValue("$now", nowMs);
            command.Parameters.AddWithValue("$id", id);
            command.ExecuteNonQuery();
        }
    }

    /// <summary>Pins or unpins an item. Pinned items never expire and sort into their own block.</summary>
    public void SetPinned(long id, bool pinned, long nowMs)
    {
        lock (_gate)
        {
            using var command = _connection.CreateCommand();
            command.CommandText = pinned
                ? "UPDATE items SET pinned = 1, pinned_at = $now WHERE id = $id;"
                : "UPDATE items SET pinned = 0, pinned_at = NULL WHERE id = $id;";
            command.Parameters.AddWithValue("$now", nowMs);
            command.Parameters.AddWithValue("$id", id);
            command.ExecuteNonQuery();
        }
    }

    public ClipItem? GetById(long id)
    {
        lock (_gate)
        {
            using var command = _connection.CreateCommand();
            command.CommandText = $"SELECT {SelectColumns} FROM items WHERE id = $id;";
            command.Parameters.AddWithValue("$id", id);
            using var reader = command.ExecuteReader();
            return reader.Read() ? Map(reader) : null;
        }
    }

    public IReadOnlyList<ClipItem> Query(string? search, ClipType? type, int limit, bool linksOnly = false) =>
        QueryCore(SelectColumns, search, type, limit, linksOnly);

    /// <summary>
    /// Same selection and order as <see cref="Query"/>, but rows carry only what the list renders:
    /// text clipped for the preview/tip and no HTML/RTF. Fetch the full row with
    /// <see cref="GetById"/> before pasting or editing.
    /// </summary>
    public IReadOnlyList<ClipItem> QueryForList(string? search, ClipType? type, int limit,
        bool linksOnly = false) =>
        QueryCore(SelectSummaryColumns, search, type, limit, linksOnly);

    private IReadOnlyList<ClipItem> QueryCore(string columns, string? search, ClipType? type, int limit,
        bool linksOnly)
    {
        var like = string.IsNullOrWhiteSpace(search) ? null : $"%{EscapeLike(search.Trim())}%";

        lock (_gate)
        {
            using var command = _connection.CreateCommand();
            command.CommandText = $"""
                SELECT {columns}
                FROM items
                WHERE ($type IS NULL OR type = $type)
                  AND ($linksOnly = 0 OR is_link = 1)
                  AND ($like IS NULL OR text LIKE $like ESCAPE '\')
                ORDER BY pinned DESC,
                         COALESCE(CASE WHEN pinned = 1 THEN pinned_at END, last_used_at) DESC,
                         id DESC
                LIMIT $limit;
                """;
            command.Parameters.AddWithValue("$type", type is null ? DBNull.Value : type.Value.ToDbValue());
            command.Parameters.AddWithValue("$linksOnly", linksOnly ? 1 : 0);
            command.Parameters.AddWithValue("$like", (object?)like ?? DBNull.Value);
            command.Parameters.AddWithValue("$limit", limit);

            using var reader = command.ExecuteReader();
            var items = new List<ClipItem>();
            while (reader.Read())
            {
                items.Add(Map(reader));
            }

            return items;
        }
    }

    /// <summary>
    /// Replaces the text of a stored item. Pinned state and usage counters survive the edit.
    /// Rich formats are dropped because the edit is plain text and keeping them would paste
    /// content that no longer matches what the user sees. Returns false when another item
    /// already owns the new content hash.
    /// </summary>
    public bool UpdateText(long id, string text, string contentHash, long nowMs)
    {
        lock (_gate)
        {
            using (var conflict = _connection.CreateCommand())
            {
                conflict.CommandText = "SELECT COUNT(*) FROM items WHERE content_hash = $hash AND id <> $id;";
                conflict.Parameters.AddWithValue("$hash", contentHash);
                conflict.Parameters.AddWithValue("$id", id);
                if (Convert.ToInt32(conflict.ExecuteScalar()) > 0)
                {
                    return false;
                }
            }

            using var command = _connection.CreateCommand();
            command.CommandText = """
                UPDATE items
                SET text = $text, content_hash = $hash, html = NULL, rtf = NULL,
                    is_link = $link, last_used_at = $now
                WHERE id = $id;
                """;
            command.Parameters.AddWithValue("$text", text);
            command.Parameters.AddWithValue("$hash", contentHash);
            command.Parameters.AddWithValue("$link", LinkText.Is(text) ? 1 : 0);
            command.Parameters.AddWithValue("$now", nowMs);
            command.Parameters.AddWithValue("$id", id);
            return command.ExecuteNonQuery() > 0;
        }
    }

    public void Delete(long id)
    {
        lock (_gate)
        {
            string? imagePath = null;

            using (var select = _connection.CreateCommand())
            {
                select.CommandText = "SELECT image_path FROM items WHERE id = $id;";
                select.Parameters.AddWithValue("$id", id);
                imagePath = select.ExecuteScalar() as string;
            }

            using var command = _connection.CreateCommand();
            command.CommandText = "DELETE FROM items WHERE id = $id;";
            command.Parameters.AddWithValue("$id", id);
            command.ExecuteNonQuery();

            if (imagePath is not null)
            {
                TryDeleteFile(imagePath);
            }
        }
    }

    /// <summary>Deletes unpinned items last used before <paramref name="cutoffMs"/>.</summary>
    public int DeleteOlderThan(long cutoffMs)
    {
        lock (_gate)
        {
            var imagePaths = new List<string>();

            using (var select = _connection.CreateCommand())
            {
                select.CommandText = "SELECT image_path FROM items WHERE pinned = 0 AND last_used_at < $cutoff AND image_path IS NOT NULL;";
                select.Parameters.AddWithValue("$cutoff", cutoffMs);
                using var reader = select.ExecuteReader();
                while (reader.Read())
                {
                    imagePaths.Add(reader.GetString(0));
                }
            }

            using var delete = _connection.CreateCommand();
            delete.CommandText = "DELETE FROM items WHERE pinned = 0 AND last_used_at < $cutoff;";
            delete.Parameters.AddWithValue("$cutoff", cutoffMs);
            var removed = delete.ExecuteNonQuery();

            foreach (var path in imagePaths)
            {
                TryDeleteFile(path);
            }

            return removed;
        }
    }

    /// <summary>Deletes history; pinned items survive unless <paramref name="includePinned"/>.</summary>
    public int Clear(bool includePinned = false)
    {
        lock (_gate)
        {
            var imagePaths = new List<string>();

            using (var select = _connection.CreateCommand())
            {
                select.CommandText = includePinned
                    ? "SELECT image_path FROM items WHERE image_path IS NOT NULL;"
                    : "SELECT image_path FROM items WHERE pinned = 0 AND image_path IS NOT NULL;";
                using var reader = select.ExecuteReader();
                while (reader.Read())
                {
                    imagePaths.Add(reader.GetString(0));
                }
            }

            using var delete = _connection.CreateCommand();
            delete.CommandText = includePinned ? "DELETE FROM items;" : "DELETE FROM items WHERE pinned = 0;";
            var removed = delete.ExecuteNonQuery();

            foreach (var path in imagePaths)
            {
                TryDeleteFile(path);
            }

            return removed;
        }
    }

    public int Count()
    {
        lock (_gate)
        {
            using var command = _connection.CreateCommand();
            command.CommandText = "SELECT COUNT(*) FROM items;";
            return Convert.ToInt32(command.ExecuteScalar());
        }
    }

    /// <summary>Counts for the filter tabs. Links are a subset of text, not a separate type.</summary>
    public ItemCounts CountByCategory()
    {
        lock (_gate)
        {
            using var command = _connection.CreateCommand();
            command.CommandText = "SELECT type, is_link, COUNT(*) FROM items GROUP BY type, is_link;";
            using var reader = command.ExecuteReader();

            var text = 0;
            var links = 0;
            var images = 0;
            var files = 0;

            while (reader.Read())
            {
                var type = ClipTypeNames.FromDbValue(reader.GetString(0));
                var isLink = reader.GetInt64(1) != 0;
                var count = Convert.ToInt32(reader.GetInt64(2));

                switch (type)
                {
                    case ClipType.Text:
                        text += count;
                        if (isLink)
                        {
                            links += count;
                        }

                        break;
                    case ClipType.Image:
                        images += count;
                        break;
                    case ClipType.File:
                        files += count;
                        break;
                }
            }

            return new ItemCounts(text, links, images, files);
        }
    }

    public void Dispose()
    {
        lock (_gate)
        {
            if (_disposed)
            {
                return;
            }

            _disposed = true;
            _connection.Dispose();
        }
    }

    /// <summary>Writes an image once per content hash; identical screenshots share one file.</summary>
    private string SaveImageLocked(string hash, byte[] png)
    {
        var path = Path.Combine(_imagesDirectory, hash + ".png");
        if (File.Exists(path))
        {
            return path;
        }

        var temp = path + ".tmp";
        File.WriteAllBytes(temp, png);
        File.Move(temp, path, overwrite: true);
        return path;
    }

    private static ClipItem Map(SqliteDataReader reader) => new()
    {
        Id = reader.GetInt64(0),
        ContentHash = reader.GetString(1),
        Type = ClipTypeNames.FromDbValue(reader.GetString(2)),
        Text = reader.IsDBNull(3) ? null : reader.GetString(3),
        Html = reader.IsDBNull(4) ? null : reader.GetString(4),
        Rtf = reader.IsDBNull(5) ? null : reader.GetString(5),
        ImagePath = reader.IsDBNull(6) ? null : reader.GetString(6),
        SourceApp = reader.IsDBNull(7) ? null : reader.GetString(7),
        SourceTitle = reader.IsDBNull(8) ? null : reader.GetString(8),
        CreatedAtMs = reader.GetInt64(9),
        LastUsedAtMs = reader.GetInt64(10),
        UseCount = reader.GetInt32(11),
        Pinned = reader.GetInt64(12) != 0,
        PinnedAtMs = reader.IsDBNull(13) ? null : reader.GetInt64(13),
        IsLink = reader.GetInt64(14) != 0,
    };

    private void Execute(string sql)
    {
        using var command = _connection.CreateCommand();
        command.CommandText = sql;
        command.ExecuteNonQuery();
    }

    private static string EscapeLike(string value) =>
        value.Replace("\\", "\\\\").Replace("%", "\\%").Replace("_", "\\_");

    private static void TryDeleteFile(string path)
    {
        try
        {
            if (File.Exists(path))
            {
                File.Delete(path);
            }
        }
        catch
        {
            // A locked image file is harmless; it is retried on the next purge.
        }
    }
}

/// <summary>Per-filter totals used by the segmented tab bar.</summary>
public readonly record struct ItemCounts(int Text, int Links, int Images, int Files)
{
    public int Total => Text + Images + Files;
}
