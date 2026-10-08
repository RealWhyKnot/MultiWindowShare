namespace MultiWindowShare.Core;

public static class DiscordPicker
{
    public const int WsExTransparent = 0x00000020;
    public const int WsExToolWindow = 0x00000080;
    public const int WsExNoActivate = 0x08000000;

    private const int Rejected = WsExTransparent | WsExToolWindow | WsExNoActivate;

    public static bool Lists(int exStyle) => (exStyle & Rejected) == 0;
}
