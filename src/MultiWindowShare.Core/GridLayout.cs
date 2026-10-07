namespace MultiWindowShare.Core;

public readonly record struct Tile(int X, int Y, int Width, int Height);

public readonly record struct SourceSize(int Width, int Height);

public readonly record struct FittedLayout(int Width, int Height, IReadOnlyList<Tile> Tiles);

public static class GridLayout
{
    // Minimized windows report no size until their first frame; a 16:9 stand-in keeps their slot.
    private const double FallbackAspect = 16 / 9.0;

    private const double CropScoreMargin = 1e-3;

    // Packs one final letterboxed rect per source, index-aligned with the input and never reordered.
    // Every arrangement in a small candidate set is scored by total displayed area and the best one
    // wins, so utilization can only match or beat a plain square grid. Aspect is always preserved.
    public static IReadOnlyList<Tile> Compute(IReadOnlyList<SourceSize> sources, int canvasWidth, int canvasHeight)
    {
        if (sources.Count == 0 || canvasWidth <= 0 || canvasHeight <= 0)
        {
            return [];
        }

        return Best(Aspects(sources), canvasWidth, canvasHeight, cropped: false).Tiles;
    }

    public static FittedLayout Fit(IReadOnlyList<SourceSize> sources, int boxWidth, int boxHeight)
    {
        if (sources.Count == 0 || boxWidth <= 0 || boxHeight <= 0)
        {
            return new FittedLayout(Math.Max(boxWidth, 2), Math.Max(boxHeight, 2), []);
        }

        (Tile[] tiles, double scale) = Best(Aspects(sources), boxWidth, boxHeight, cropped: true);

        double largestSourceRatio = 0;
        for (int i = 0; i < tiles.Length; i++)
        {
            if (sources[i].Width > 0 && sources[i].Height > 0)
            {
                largestSourceRatio = Math.Max(largestSourceRatio, sources[i].Width / (tiles[i].Width * scale));
            }
        }

        if (largestSourceRatio > 0)
        {
            scale *= Math.Min(1, largestSourceRatio);
        }

        (int minX, int minY, int maxX, int maxY) = Bounds(tiles);
        var fitted = new Tile[tiles.Length];
        for (int i = 0; i < tiles.Length; i++)
        {
            Tile t = tiles[i];
            int left = Scale(t.X - minX, scale);
            int top = Scale(t.Y - minY, scale);
            fitted[i] = new Tile(left, top, Scale(t.X + t.Width - minX, scale) - left, Scale(t.Y + t.Height - minY, scale) - top);
        }

        return new FittedLayout(EvenWithin(Scale(maxX - minX, scale), boxWidth), EvenWithin(Scale(maxY - minY, scale), boxHeight), fitted);
    }

    private static double[] Aspects(IReadOnlyList<SourceSize> sources)
    {
        var aspects = new double[sources.Count];
        for (int i = 0; i < aspects.Length; i++)
        {
            SourceSize s = sources[i];
            aspects[i] = s.Width > 0 && s.Height > 0 ? s.Width / (double)s.Height : FallbackAspect;
        }

        return aspects;
    }

    private static (Tile[] Tiles, double Scale) Best(double[] aspects, int canvasWidth, int canvasHeight, bool cropped)
    {
        int n = aspects.Length;
        Tile[]? best = null;
        double bestScale = 1;
        double bestScore = -1;

        void Consider(Tile[] candidate)
        {
            double area = 0;
            foreach (Tile t in candidate)
            {
                area += (double)t.Width * t.Height;
            }

            double scale = 1;
            if (cropped)
            {
                (int minX, int minY, int maxX, int maxY) = Bounds(candidate);
                scale = Math.Min(canvasWidth / (double)(maxX - minX), canvasHeight / (double)(maxY - minY));
            }

            double score = area * scale * scale;
            if (best is null || score > (cropped ? bestScore * (1 + CropScoreMargin) : bestScore))
            {
                best = candidate;
                bestScale = scale;
                bestScore = score;
            }
        }

        // Justified candidates go first and ties keep the earlier candidate, so equal-area
        // arrangements prefer justified over uniform and fewer rows over more (two matching
        // windows land side by side, not stacked).
        for (int rows = 1; rows <= n; rows++)
        {
            Consider(JustifiedRows(aspects, rows, canvasWidth, canvasHeight));
        }

        for (int cols = n; cols >= 1; cols--)
        {
            Consider(UniformGrid(aspects, cols, canvasWidth, canvasHeight));
        }

        return (best!, bestScale);
    }

    private static (int MinX, int MinY, int MaxX, int MaxY) Bounds(Tile[] tiles)
    {
        int minX = int.MaxValue, minY = int.MaxValue, maxX = int.MinValue, maxY = int.MinValue;
        foreach (Tile t in tiles)
        {
            minX = Math.Min(minX, t.X);
            minY = Math.Min(minY, t.Y);
            maxX = Math.Max(maxX, t.X + t.Width);
            maxY = Math.Max(maxY, t.Y + t.Height);
        }

        return (minX, minY, maxX, maxY);
    }

    private static int Scale(int edge, double scale) => (int)Math.Round(edge * scale);

    private static int EvenWithin(int size, int limit) => Math.Max(2, Math.Min(size + (size & 1), Math.Max(limit, 2)));

    // Every source in a row shares the row's height and gets width proportional to its aspect, so a
    // row has no internal bars; row heights grow to spend the whole canvas height where they can.
    private static Tile[] JustifiedRows(double[] aspects, int rowCount, int canvasWidth, int canvasHeight)
    {
        int n = aspects.Length;
        int[] counts = PartitionByAspect(aspects, rowCount);

        var rowAspect = new double[rowCount];
        int index = 0;
        for (int j = 0; j < rowCount; j++)
        {
            for (int k = 0; k < counts[j]; k++)
            {
                rowAspect[j] += aspects[index++];
            }
        }

        // Start every row at an equal share, then waterfill leftover height into rows that can
        // still widen (a row is capped once it spans the full canvas width).
        var caps = new double[rowCount];
        var heights = new double[rowCount];
        double used = 0;
        for (int j = 0; j < rowCount; j++)
        {
            caps[j] = canvasWidth / rowAspect[j];
            heights[j] = Math.Min(canvasHeight / (double)rowCount, caps[j]);
            used += heights[j];
        }

        for (int pass = 0; pass < rowCount; pass++)
        {
            double leftover = canvasHeight - used;
            int uncapped = 0;
            for (int j = 0; j < rowCount; j++)
            {
                if (heights[j] < caps[j] - 0.01)
                {
                    uncapped++;
                }
            }

            if (leftover < 0.01 || uncapped == 0)
            {
                break;
            }

            double add = leftover / uncapped;
            for (int j = 0; j < rowCount; j++)
            {
                if (heights[j] < caps[j] - 0.01)
                {
                    double grown = Math.Min(heights[j] + add, caps[j]);
                    used += grown - heights[j];
                    heights[j] = grown;
                }
            }
        }

        // Cumulative rounding keeps neighbours flush: each edge is rounded once and shared.
        var tiles = new Tile[n];
        double y = (canvasHeight - used) / 2;
        index = 0;
        for (int j = 0; j < rowCount; j++)
        {
            int top = (int)Math.Round(y);
            int tileHeight = (int)Math.Round(y + heights[j]) - top;
            double x = (canvasWidth - (rowAspect[j] * heights[j])) / 2;
            for (int k = 0; k < counts[j]; k++, index++)
            {
                int left = (int)Math.Round(x);
                x += aspects[index] * heights[j];
                tiles[index] = new Tile(left, top, (int)Math.Round(x) - left, tileHeight);
            }

            y += heights[j];
        }

        return tiles;
    }

    // Contiguous split into rowCount groups of roughly equal aspect sum, so rows come out with
    // similar widths. Order is never changed.
    private static int[] PartitionByAspect(double[] aspects, int rowCount)
    {
        double total = 0;
        foreach (double a in aspects)
        {
            total += a;
        }

        double target = total / rowCount;
        var counts = new int[rowCount];
        int row = 0;
        double sum = 0;
        for (int i = 0; i < aspects.Length; i++)
        {
            counts[row]++;
            sum += aspects[i];
            int sourcesLeft = aspects.Length - i - 1;
            int rowsLeft = rowCount - row - 1;
            if (rowsLeft > 0 && sourcesLeft >= rowsLeft && (sum >= target || sourcesLeft == rowsLeft))
            {
                row++;
                sum = 0;
            }
        }

        return counts;
    }

    // Equal cells with per-cell letterboxing; beats justified rows when very different aspects
    // would otherwise share one row height. A partial last row is centred.
    private static Tile[] UniformGrid(double[] aspects, int cols, int canvasWidth, int canvasHeight)
    {
        int n = aspects.Length;
        int rows = (n + cols - 1) / cols;
        double cellWidth = canvasWidth / (double)cols;
        double cellHeight = canvasHeight / (double)rows;

        var tiles = new Tile[n];
        for (int i = 0; i < n; i++)
        {
            int col = i % cols;
            int row = i / cols;
            int inRow = Math.Min(cols, n - (row * cols));
            double rowLeft = (canvasWidth - (inRow * cellWidth)) / 2;
            double w = Math.Min(cellWidth, cellHeight * aspects[i]);
            double h = w / aspects[i];
            double x = rowLeft + (col * cellWidth) + ((cellWidth - w) / 2);
            double y = (row * cellHeight) + ((cellHeight - h) / 2);
            int left = (int)Math.Round(x);
            int top = (int)Math.Round(y);
            tiles[i] = new Tile(left, top, (int)Math.Round(x + w) - left, (int)Math.Round(y + h) - top);
        }

        return tiles;
    }
}
