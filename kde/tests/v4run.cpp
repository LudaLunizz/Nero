// v4run FILE.mjs: import the module in Qt's QJSEngine (V4, KWin's JS engine), call its main(), print the result.
#include <QCoreApplication>
#include <QFileInfo>
#include <QJSEngine>
#include <cstdio>
int main(int argc, char **argv) {
  QCoreApplication app(argc, argv);
  if (argc < 2) { fprintf(stderr, "usage: v4run file.mjs\n"); return 2; }
  QJSEngine eng;
  eng.installExtensions(QJSEngine::ConsoleExtension);
  QJSValue mod = eng.importModule(QFileInfo(argv[1]).absoluteFilePath());
  if (mod.isError()) { printf("IMPORT ERROR: %s (%s:%d)\n", qPrintable(mod.toString()), qPrintable(mod.property("fileName").toString()), mod.property("lineNumber").toInt()); return 1; }
  QJSValue r = mod.property("main").call();
  if (r.isError()) { printf("RUN ERROR: %s (%s:%d)\n", qPrintable(r.toString()), qPrintable(r.property("fileName").toString()), r.property("lineNumber").toInt()); return 1; }
  printf("%s\n", qPrintable(r.toString()));
  return r.toString().startsWith("FAIL") ? 1 : 0;
}
