/* -----------------------------------------------------------------------
 * GGPO.net (http://ggpo.net)  -  Copyright 2009 GroundStorm Studios, LLC.
 *
 * Use of this software is governed by the MIT license that can be found
 * in the LICENSE file.
 */

#include "types.h"

#include <time.h>

uint32
Platform::GetCurrentTimeMS()
{
   static const unsigned long long start = [] {
      struct timespec now;
      if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) {
         abort();
      }
      return static_cast<unsigned long long>(now.tv_sec) * 1000 +
             static_cast<unsigned long long>(now.tv_nsec) / 1000000;
   }();

   struct timespec now;
   if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) {
      abort();
   }
   const unsigned long long current =
      static_cast<unsigned long long>(now.tv_sec) * 1000 +
      static_cast<unsigned long long>(now.tv_nsec) / 1000000;
   return static_cast<uint32>(current - start);
}

