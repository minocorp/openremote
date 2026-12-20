using Microsoft.Windows.ApplicationModel.Resources;
using OpenRemote.Core;

namespace OpenRemote.App.Platform;

internal sealed class MrtStringTable : IStringTable
{
    private readonly ResourceManager manager = new();
    private readonly Dictionary<string, ResourceContext> contexts = [];

    public string? Find(string language, string key) =>
        manager.MainResourceMap.TryGetValue("Resources/" + key.Replace('.', '/'), Context(language))?.ValueAsString;

    private ResourceContext Context(string language)
    {
        if (!contexts.TryGetValue(language, out var context))
        {
            context = manager.CreateResourceContext();
            if (language.Length > 0)
            {
                context.QualifierValues[KnownResourceQualifierName.Language] = language;
            }
            contexts[language] = context;
        }
        return context;
    }
}
