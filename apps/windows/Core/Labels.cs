namespace OpenRemote.Core;

public interface IStringTable
{
    string? Find(string language, string key);
}

public sealed class Labels(IStringTable table, string language)
{
    public string Language => language;

    public string Label(string key) => table.Find(language, key) ?? key;
}
