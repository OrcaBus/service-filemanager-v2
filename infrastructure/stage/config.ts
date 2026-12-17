import { StageName } from '@orcabus/platform-cdk-constructs/shared-config/accounts';
import { FileManagerV2StackProps } from './deployment-stack';
import { QueryApiConfig } from './query-api';

/** The beta-dev account which has the test buckets. */
const BETA_DEV_ACCOUNT = '042906701326';

/** The Query API in each stage, only BETA does for now, reading the test buckets. */
const QUERY_API: Partial<Record<StageName, QueryApiConfig>> = {
  BETA: {
    buckets: [1, 2, 3, 4, 5].map((n) => ({
      bucket: `filemanager-test-0${n}-${BETA_DEV_ACCOUNT}-ap-southeast-2-an`,
      account: BETA_DEV_ACCOUNT,
    })),
  },
};

export const getStackProps = (stage: StageName): FileManagerV2StackProps => {
  return {
    stage: stage,
    queryApi: QUERY_API[stage],
  };
};
