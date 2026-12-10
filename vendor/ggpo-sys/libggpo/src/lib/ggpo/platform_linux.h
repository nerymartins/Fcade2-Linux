/* -----------------------------------------------------------------------
 * GGPO.net (http://ggpo.net)  -  Copyright 2009 GroundStorm Studios, LLC.
 *
 * Use of this software is governed by the MIT license that can be found
 * in the LICENSE file.
 */

#ifndef _GGPO_LINUX_H_
#define _GGPO_LINUX_H_

#include <errno.h>
#include <arpa/inet.h>
#include <limits.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <time.h>
#include <unistd.h>
#include <stdlib.h>
#include <netinet/in.h>

typedef int SOCKET;
typedef int HANDLE;

#ifndef INVALID_SOCKET
#define INVALID_SOCKET (-1)
#endif

#ifndef SOCKET_ERROR
#define SOCKET_ERROR (-1)
#endif

inline int
sprintf_s(char *buffer, size_t size, const char *format, ...)
{
   va_list args;
   va_start(args, format);
   const int result = vsnprintf(buffer, size, format, args);
   va_end(args);
   if (result < 0 || static_cast<size_t>(result) >= size) {
      if (size > 0) {
         buffer[size - 1] = '\0';
      }
      return -1;
   }
   return result;
}

inline int
vsprintf_s(char *buffer, size_t size, const char *format, va_list args)
{
   const int result = vsnprintf(buffer, size, format, args);
   if (result < 0 || static_cast<size_t>(result) >= size) {
      if (size > 0) {
         buffer[size - 1] = '\0';
      }
      return -1;
   }
   return result;
}

inline int
strncat_s(char *destination, size_t size, const char *source, size_t count)
{
   const size_t current = strnlen(destination, size);
   if (current == size) {
      return ERANGE;
   }
   const size_t available = size - current - 1;
   const size_t length = strnlen(source, count);
   if (length > available) {
      destination[current] = '\0';
      return ERANGE;
   }
   memcpy(destination + current, source, length);
   destination[current + length] = '\0';
   return 0;
}

template <size_t N>
inline int
strcpy_s(char (&destination)[N], const char *source)
{
   const size_t length = strlen(source);
   if (length >= N) {
      destination[0] = '\0';
      return ERANGE;
   }
   memcpy(destination, source, length + 1);
   return 0;
}

inline int
fopen_s(FILE **file, const char *path, const char *mode)
{
   *file = fopen(path, mode);
   return *file ? 0 : errno;
}

inline void
Sleep(unsigned int milliseconds)
{
   struct timespec request = {
      static_cast<time_t>(milliseconds / 1000),
      static_cast<long>(milliseconds % 1000) * 1000000
   };
   while (nanosleep(&request, &request) == -1 && errno == EINTR) {
   }
}

class Platform {
public:  // types
   typedef pid_t ProcessID;

public:  // functions
   static ProcessID GetProcessID() { return getpid(); }
   static void AssertFailed(char *msg) { fprintf(stderr, "%s\n", msg); abort(); }
   static int GetConfigInt(const char *) { return 0; }
   static bool GetConfigBool(const char *) { return false; }
   static uint32 GetCurrentTimeMS();
};

#endif
