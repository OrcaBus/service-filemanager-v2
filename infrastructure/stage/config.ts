import { StageName } from '@orcabus/platform-cdk-constructs/shared-config/accounts';
import { FileManagerV2StackProps } from './deployment-stack';

export const getStackProps = (stage: StageName): FileManagerV2StackProps => {
  return {
    stage: stage,
  };
};
