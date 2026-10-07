namespace MultiWindowShare.Core;

public sealed class SettledSize(long settleMs)
{
    private int _pendingWidth;
    private int _pendingHeight;
    private long _pendingSince;

    public int Width { get; private set; }

    public int Height { get; private set; }

    public bool Offer(int width, int height, long nowMs)
    {
        if (width == Width && height == Height)
        {
            _pendingWidth = 0;
            _pendingHeight = 0;
            return false;
        }

        if (Width == 0 && Height == 0)
        {
            Width = width;
            Height = height;
            return true;
        }

        if (width != _pendingWidth || height != _pendingHeight)
        {
            _pendingWidth = width;
            _pendingHeight = height;
            _pendingSince = nowMs;
            return false;
        }

        if (nowMs - _pendingSince < settleMs)
        {
            return false;
        }

        Width = width;
        Height = height;
        _pendingWidth = 0;
        _pendingHeight = 0;
        return true;
    }
}
