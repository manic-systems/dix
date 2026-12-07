pub const QUERY_REFERENCES: &str = "
  SELECT vp.path FROM ValidPaths root
  JOIN Refs ON referrer = root.id
  JOIN ValidPaths vp ON reference = vp.id
  WHERE root.path = ?;
";

pub const QUERY_CLOSURE_PATH_INFO: &str = "
  WITH RECURSIVE
    graph(p) AS (
      SELECT id
      FROM ValidPaths
      WHERE path = ?
    UNION
      SELECT reference FROM Refs
      JOIN graph ON referrer = p
    )
  SELECT path, narSize from graph
  JOIN ValidPaths ON p = id
  ORDER BY path;
";
