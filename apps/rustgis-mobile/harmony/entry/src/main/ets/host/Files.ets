import { fileIo as fs, picker } from '@kit.CoreFileKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { AppContext } from './AppContext';
import { Busy } from './Busy';
import { cleanName, emit } from './Events';

interface SaveArg {
  name: string;
  tempPath: string;
  project: boolean;
}

interface WriteBackArg {
  document: string;
  name: string;
  tempPath: string;
}

function describe(e: Object): string {
  const error = e as BusinessError;
  if (error !== undefined && error !== null && error.message !== undefined && error.message.length > 0) {
    return error.message;
  }
  return JSON.stringify(e);
}

let pickSerial: number = 0;

function suffixesFor(purpose: string): Array<string> {
  if (purpose === 'assistantPicture') {
    return ['Images|.jpg,.jpeg,.png,.webp,.bmp'];
  }
  if (purpose === 'assistantData' || purpose === 'assistantTable') {
    return ['Data|.csv,.tsv,.txt,.xlsx,.json,.geojson,.gpkg,.shp,.kml,.kmz,.zip,.tif,.tiff'];
  }
  if (purpose === 'shapefile' || purpose === 'vector') {
    return ['GIS data|.geojson,.json,.gpkg,.shp,.dbf,.shx,.prj,.cpg,.kml,.kmz,.gpx,.fgb,.parquet'];
  }
  return []; // No filter: whatever the request names, the picker shows it.
}

function fileNameOf(uri: string): string {
  const cut = uri.lastIndexOf('/');
  const raw = cut >= 0 ? uri.substring(cut + 1) : uri;
  let decoded = raw;
  try {
    decoded = decodeURIComponent(raw);
  } catch (e) {
    decoded = raw;
  }
  return cleanName(decoded.length > 0 ? decoded : 'picked');
}

function copyUriToFile(uri: string, destPath: string): void {
  const src = fs.openSync(uri, fs.OpenMode.READ_ONLY);
  try {
    fs.copyFileSync(src.fd, destPath);
  } finally {
    fs.closeSync(src);
  }
}

function writeFileToUri(srcPath: string, uri: string): void {
  const dst = fs.openSync(uri, fs.OpenMode.READ_WRITE | fs.OpenMode.TRUNC);
  try {
    fs.copyFileSync(srcPath, dst.fd);
  } finally {
    fs.closeSync(dst);
  }
}

function removeQuietly(path: string): void {
  try {
    fs.unlinkSync(path);
  } catch (e) {
    // The temporary is already gone, or the platform will clear the cache itself.
  }
}

function uniqueSuffix(): string {
  pickSerial += 1;
  return `${Date.now()}_${pickSerial}`;
}

export class Files {
  static pick(purpose: string): string {
    const ctx = AppContext.context;
    if (ctx === undefined) {
      return 'err\tthe application context isn\'t ready yet';
    }
    try {
      const options = new picker.DocumentSelectOptions();
      options.maxSelectNumber = 50;
      const filters = suffixesFor(purpose);
      if (filters.length > 0) {
        options.fileSuffixFilters = filters;
      }
      const docPicker = new picker.DocumentViewPicker(ctx);
      Busy.beginPicking();
      docPicker.select(options).then((uris: Array<string>) => {
        Busy.endPicking();
        if (uris === undefined || uris.length === 0) {
          emit('cancelled');
          return;
        }
        Files.copyPicked(purpose, uris);
      }).catch((e: Object) => {
        Busy.endPicking();
        // Closing the picker arrives here on some devices and as an empty list on others.
        emit('cancelled');
      });
      return 'ok';
    } catch (e) {
      return `err\t${describe(e as Object)}`;
    }
  }

  private static copyPicked(purpose: string, uris: Array<string>): void {
    Busy.beginWork();
    const run = async (): Promise<void> => {
      let copied = 0;
      for (let i = 0; i < uris.length; i++) {
        const uri = uris[i];
        const name = fileNameOf(uri);
        const dir = `${AppContext.filesDir}/picked/${uniqueSuffix()}`;
        const dest = `${dir}/${name}`;
        try {
          fs.mkdirSync(dir, true);
          copyUriToFile(uri, dest);
          emit(`picked\t${purpose}\t${name}\t${dest}`);
          copied += 1;
        } catch (e) {
          emit(`failed\t${name}: ${describe(e as Object)}`);
        }
      }
      if (copied === 0) {
        emit(`ended\t${purpose}`);
      }
    };
    run().catch((e: Object) => {
      emit(`failed\t${describe(e as Object)}`);
      emit(`ended\t${purpose}`);
    }).finally(() => {
      Busy.endWork();
    });
  }

  static save(arg: string): string {
    const ctx = AppContext.context;
    if (ctx === undefined) {
      return 'err\tthe application context isn\'t ready yet';
    }
    let request: SaveArg;
    try {
      request = JSON.parse(arg) as SaveArg;
    } catch (e) {
      return 'err\tthe save request wasn\'t understood';
    }
    const name = cleanName(request.name);
    const tempPath = request.tempPath;
    const isProject = request.project === true;
    try {
      const options = new picker.DocumentSaveOptions();
      options.newFileNames = [name];
      const docPicker = new picker.DocumentViewPicker(ctx);
      Busy.beginPicking();
      docPicker.save(options).then((uris: Array<string>) => {
        Busy.endPicking();
        if (uris === undefined || uris.length === 0) {
          if (isProject) {
            emit(`project-save-failed\tThe save was cancelled.`);
          } else {
            emit('cancelled');
          }
          removeQuietly(tempPath);
          return;
        }
        Files.writeSaved(name, tempPath, isProject, uris[0]);
      }).catch((e: Object) => {
        Busy.endPicking();
        const why = describe(e);
        if (isProject) {
          emit(`project-save-failed\t${why}`);
        } else {
          emit(`cancelled`);
        }
        removeQuietly(tempPath);
      });
      return 'ok';
    } catch (e) {
      return `err\t${describe(e as Object)}`;
    }
  }

  private static writeSaved(name: string, tempPath: string, isProject: boolean, uri: string): void {
    Busy.beginWork();
    try {
      writeFileToUri(tempPath, uri);
      if (isProject) {
        // The shell remembers the document behind the project so later saves write back to it.
        emit(`project-document\t${uri}`);
        emit(`project-saved\t${name}`);
      } else {
        emit(`saved\t${name}`);
      }
    } catch (e) {
      const why = describe(e as Object);
      if (isProject) {
        emit(`project-save-failed\t${why}`);
      } else {
        emit(`failed\t${why}`);
      }
    } finally {
      removeQuietly(tempPath);
      Busy.endWork();
    }
  }

  static writeBack(arg: string): string {
    let request: WriteBackArg;
    try {
      request = JSON.parse(arg) as WriteBackArg;
    } catch (e) {
      return 'err\tthe write-back request wasn\'t understood';
    }
    const name = cleanName(request.name);
    const tempPath = request.tempPath;
    const document = request.document;
    Busy.beginWork();
    try {
      writeFileToUri(tempPath, document);
      removeQuietly(tempPath);
      emit(`project-saved\t${name}`);
    } catch (e) {
      // The document couldn't be overwritten (moved, read-only, permission gone). Keep the
      // complete copy the shell just produced and say where, so nothing is lost.
      const why = describe(e as Object).replace(/[\t\r\n]+/g, ' ').trim();
      const keptDir = `${AppContext.filesDir}/saved`;
      const keptPath = `${keptDir}/${uniqueSuffix()}_${name}`;
      try {
        fs.mkdirSync(keptDir, true);
        fs.copyFileSync(tempPath, keptPath);
        removeQuietly(tempPath);
        emit(`write-back-failed\t${name}\t${why}\t${keptPath}`);
      } catch (keepError) {
        // Even the copy failed; leave the outbox copy in place and report its path.
        emit(`write-back-failed\t${name}\t${why}\t${tempPath}`);
      }
    } finally {
      Busy.endWork();
    }
    return 'ok';
  }
}