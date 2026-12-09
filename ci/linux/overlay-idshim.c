/* A library for LD_PRELOAD, made and used by ci/linux/overlay-run.sh. The user namespace of that run maps one account only:
 * every file of the system (root's in the container the run stands in for) is owned by "nobody" (65534) there, and a program
 * that wants the system's programs root-owned (p-act's trust of ssh-keygen: the program and every directory above it) refuses
 * them. This library makes the owner and the group of what a stat call reports read as root (0) where the namespace reads
 * them as 65534, and the directories / and /etc (which the run makes with the account's own ownership, as the top directory
 * of a writable overlay has it) as root's too; nothing else: the account's other files, the modes, the sizes and the times are the file
 * system's. It is no fakeroot: no call is made to lie about who the process is, only about who owns what the namespace cannot
 * name. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <sys/types.h>

#define NOBODY 65534

/* The two directories that are root's, found when the library is loaded: their devices and inode numbers. */
static int have_dirs;
static dev_t dir_dev[2];
static ino_t dir_ino[2];

static int is_dir(dev_t dev, ino_t ino) {
  if (!have_dirs) return 0;
  return (dev == dir_dev[0] && ino == dir_ino[0]) || (dev == dir_dev[1] && ino == dir_ino[1]);
}
static void ids(struct stat *s) {
  int d = is_dir(s->st_dev, s->st_ino);
  if (s->st_uid == NOBODY || d) s->st_uid = 0;
  if (s->st_gid == NOBODY || d) s->st_gid = 0;
}
static void ids64(struct stat64 *s) {
  int d = is_dir(s->st_dev, s->st_ino);
  if (s->st_uid == NOBODY || d) s->st_uid = 0;
  if (s->st_gid == NOBODY || d) s->st_gid = 0;
}

#define PATH_STAT(name, type, fix)                                                                     \
  int name(const char *path, struct type *s) {                                                         \
    static int (*real)(const char *, struct type *);                                                   \
    if (!real) real = (int (*)(const char *, struct type *))dlsym(RTLD_NEXT, #name);                   \
    int r = real(path, s);                                                                             \
    if (r == 0) fix(s);                                                                                \
    return r;                                                                                          \
  }
#define FD_STAT(name, type, fix)                                                                       \
  int name(int fd, struct type *s) {                                                                   \
    static int (*real)(int, struct type *);                                                            \
    if (!real) real = (int (*)(int, struct type *))dlsym(RTLD_NEXT, #name);                            \
    int r = real(fd, s);                                                                               \
    if (r == 0) fix(s);                                                                                \
    return r;                                                                                          \
  }
#define AT_STAT(name, type, fix)                                                                       \
  int name(int dirfd, const char *path, struct type *s, int flags) {                                   \
    static int (*real)(int, const char *, struct type *, int);                                         \
    if (!real) real = (int (*)(int, const char *, struct type *, int))dlsym(RTLD_NEXT, #name);         \
    int r = real(dirfd, path, s, flags);                                                               \
    if (r == 0) fix(s);                                                                                \
    return r;                                                                                          \
  }

PATH_STAT(stat, stat, ids)
PATH_STAT(lstat, stat, ids)
FD_STAT(fstat, stat, ids)
AT_STAT(fstatat, stat, ids)
PATH_STAT(stat64, stat64, ids64)
PATH_STAT(lstat64, stat64, ids64)
FD_STAT(fstat64, stat64, ids64)
AT_STAT(fstatat64, stat64, ids64)

int statx(int dirfd, const char *path, int flags, unsigned int mask, struct statx *s) {
  static int (*real)(int, const char *, int, unsigned int, struct statx *);
  if (!real) real = (int (*)(int, const char *, int, unsigned int, struct statx *))dlsym(RTLD_NEXT, "statx");
  int r = real(dirfd, path, flags, mask, s);
  if (r == 0) {
    int d = is_dir(makedev(s->stx_dev_major, s->stx_dev_minor), s->stx_ino);
    if (s->stx_uid == NOBODY || d) s->stx_uid = 0;
    if (s->stx_gid == NOBODY || d) s->stx_gid = 0;
  }
  return r;
}

__attribute__((constructor)) static void find_dirs(void) {
  static const char *const names[2] = {"/", "/etc"};
  struct stat st;
  for (int i = 0; i < 2; i++) {
    if (stat(names[i], &st) != 0) return;
    dir_dev[i] = st.st_dev;
    dir_ino[i] = st.st_ino;
  }
  have_dirs = 1;
}
